#!/usr/bin/env -S uv run --script
# /// script
# requires-python = ">=3.11"
# dependencies = ["tomli-w==1.2.0"]
# ///
"""Install the internal APK on one selected phone and import its initial library setup."""
import argparse
import hashlib
import os
import re
from pathlib import Path
import secrets
import subprocess
import tomllib

import tomli_w

ROOT = Path(__file__).resolve().parent.parent
PACKAGE = "org.textamp.mobile"
HELPER = PACKAGE + ".test"
PROVIDERS = ("navidrome", "folder", "audiomuse")


def mac_dir(role):
    base = os.environ.get(f"XDG_{role}_HOME") or Path.home() / "Library/Application Support"
    current = Path(base) / "presa"
    previous = Path(base) / "textamp"
    return previous if previous.is_dir() and not current.exists() else current


def load(path):
    try:
        return tomllib.loads(path.read_text())
    except (UnicodeError, ValueError):
        raise SystemExit(f"Malformed setup file: {path.name}") from None


def portable_setup(config_dir, data_dir):
    config = load(config_dir / "config.toml")
    setup = {key: config[key] for key in ("navidrome_sources", "default_navidrome",
             "audiomuse_connections", "sonic_disabled_libraries", "playback") if key in config}
    folders = [f.copy() for f in config.get("folder_sources", []) if f["kind"] == "webdav"]
    setup["folder_sources"] = folders
    ids = {
        "folder": {f["id"] for f in folders},
        "navidrome": {s["id"] for s in setup.get("navidrome_sources", [])},
        "audiomuse": set(setup.get("audiomuse_connections", {})),
    }
    if not (ids["folder"] or ids["navidrome"]):
        raise SystemExit("No portable music libraries in the selected Mac setup.")
    if config.get("default_folder_source") in ids["folder"]:
        setup["default_folder_source"] = config["default_folder_source"]
    setup["ui"] = {k: v for k, v in config.get("ui", {}).items()
                   if not k.startswith("desktop_") and k not in ("window", "ui_scale",
                   "last_windowed_mode", "command_history", "last_playlist_destinations")}
    files = {}
    for provider in PROVIDERS:
        name = f"{provider}-credentials.toml"
        path = data_dir / name
        values = load(path) if path.exists() else {}
        values = {k: v for k, v in values.items() if k in ids[provider]}
        if provider == "folder":
            for folder in folders:
                key = folder.pop("password_env", None)
                if key and folder.get("username"):
                    if key not in os.environ:
                        raise SystemExit("A configured WebDAV credential is unavailable on this Mac.")
                    values[folder["id"]] = os.environ[key]
        if provider == "navidrome" and ids[provider] - values.keys():
            raise SystemExit("A configured Navidrome sign-in is missing its saved credential.")
        files[name] = tomli_w.dumps(values).encode() if values else None
    files["config.toml"] = tomli_w.dumps(setup).encode()
    return files


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--serial", required=True)
    parser.add_argument("--config-dir", type=Path, default=mac_dir("CONFIG"))
    parser.add_argument("--data-dir", type=Path, default=mac_dir("DATA"))
    parser.add_argument("--update-only", action="store_true", help="keep the phone's current setup")
    args = parser.parse_args()
    sdk = Path(os.environ.get("ANDROID_HOME") or Path.home() / "Library/Android/sdk")
    adb = [str(sdk / "platform-tools/adb"), "-s", args.serial]

    def run(*args, **kwargs):
        return subprocess.run(adb + list(args), check=True, stdout=subprocess.PIPE, **kwargs).stdout

    apk = ROOT / "android/app/build/outputs/apk/internal/app-internal.apk"
    if not apk.is_file():
        apk = ROOT / "target/android-phone/presa-internal.apk"
    helper_apk = ROOT / "android/app/build/outputs/apk/androidTest/debug/app-debug-androidTest.apk"
    if not args.update_only:
        versions = [p for p in (sdk / "build-tools").iterdir() if re.fullmatch(r"\d+(?:\.\d+)*", p.name)]
        signer = max(versions, key=lambda p: tuple(map(int, p.name.split(".")))) / "apksigner"

        def certificate(path):
            output = subprocess.check_output([signer, "verify", "--print-certs", path])
            matches = re.findall(rb"^Signer #\d+ certificate SHA-256 digest: ([0-9a-f]{64})$", output, re.M)
            if len(matches) != 1:
                raise SystemExit("Expected an internal APK with one verified signer.")
            return matches[0]

        if certificate(apk) != certificate(helper_apk):
            raise SystemExit("Presa and the setup helper must have the same signing certificate.")
    run("get-state")
    files = None if args.update_only else portable_setup(args.config_dir, args.data_dir)
    run("install", "--no-incremental", "-r", str(apk))
    if files is None:
        return
    installed = ("package:" + HELPER).encode() in run("shell", "pm", "list", "packages", HELPER).splitlines()
    run("install", "--no-incremental", "-r", str(helper_apk))
    stage = "/data/local/tmp/presa-" + secrets.token_hex(16)
    try:
        run("shell", f"umask 077 && mkdir {stage}")
        try:
            checks = [hashlib.sha256(v).hexdigest() if v is not None else "-" for v in files.values()]
            files["manifest"] = "\n".join(checks).encode()
            for name, content in files.items():
                if content is not None:
                    run("shell", "-T", f"umask 077 && cat > {stage}/{name}", input=content)
            result = run("shell", "am", "instrument", "-w", "-e", "class",
                         "org.presa.mobile.InstallSetupTest", "-e", "setupStage", stage,
                         HELPER + "/androidx.test.runner.AndroidJUnitRunner")
            if b"Existing phone setup differs. Import stopped." in result:
                raise SystemExit("The phone already has different Presa settings. Its setup was preserved.")
            if b"OK (1 test)" not in result:
                raise SystemExit("Presa was installed, but the setup helper could not verify the import.")
        finally:
            run("shell", "rm", "-rf", stage)
    finally:
        if not installed:
            run("uninstall", HELPER)
    print("Installed Presa and verified the imported library setup.")


if __name__ == "__main__":
    main()

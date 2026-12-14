"""Exercise Now Playing from the Library root on an isolated running Android emulator."""
import argparse
import re
import atexit
import uuid
import subprocess
import time
from xml.etree import ElementTree

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("serial")
serial = parser.parse_args().serial


def shell(*args):
    return subprocess.check_output(["adb", "-s", serial, "shell", *map(str, args)], text=True)


def wait_for(label):
    deadline = time.monotonic() + 15
    while time.monotonic() < deadline:
        shell("uiautomator", "dump", dump_path)
        xml = shell("cat", dump_path)
        if "<?xml" not in xml or "</hierarchy>" not in xml:
            continue
        root = ElementTree.fromstring(xml[xml.index("<?xml"):xml.index("</hierarchy>") + len("</hierarchy>")])
        for node in root.iter("node"):
            if label in (node.get("text"), node.get("content-desc")):
                return tuple(map(int, re.findall(r'\d+', node.get("bounds"))))
    raise AssertionError(f"Could not reach {label}")


if shell("getprop", "ro.kernel.qemu").strip() != "1":
    raise SystemExit("Use a fixture emulator.")
dump_path = f"/data/local/tmp/presa-{uuid.uuid4().hex}.xml"
atexit.register(shell, "rm", "-f", dump_path)
shell("am", "start", "-W", "-n", "org.textamp.mobile/org.presa.mobile.PhoneActivity")
a, b, c, d = wait_for("Next Track")
x, y = a // 2, (b + d) // 2
shell("input", "swipe", x, y, x, y // 2, 380)
a, b, c, d = wait_for("Minimize Now Playing")
x, handle = (a + c) // 2, (b + d) // 2
shell("input", "swipe", x, handle, x, handle + (d - b), 550)
wait_for("Minimize Now Playing")
shell("input", "swipe", x, handle, x, y, 500)
wait_for("Artists")
a, b, c, d = wait_for("Next Track")
shell("input", "tap", a // 2, (b + d) // 2)
wait_for("Minimize Now Playing")
shell("input", "keyevent", "KEYCODE_BACK")
wait_for("Artists")
print("Now Playing swipe, snap-back, dismissal, tap, and system Back passed.")

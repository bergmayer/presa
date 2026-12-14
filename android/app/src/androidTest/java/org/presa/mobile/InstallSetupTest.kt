package org.presa.mobile

import android.os.ParcelFileDescriptor
import java.nio.file.Files
import androidx.test.platform.app.InstrumentationRegistry
import java.io.File
import java.security.MessageDigest
import org.junit.Assume.assumeTrue
import org.junit.Test

class InstallSetupTest {
    @Test fun importPrivateSetup() {
        val stage = InstrumentationRegistry.getArguments().getString("setupStage")
        assumeTrue(stage != null)
        require(stage!!.matches(Regex("/data/local/tmp/presa-[0-9a-f]{32}")))
        val instrumentation = InstrumentationRegistry.getInstrumentation()
        val root = instrumentation.targetContext.filesDir
        val files = listOf("navidrome-credentials.toml", "folder-credentials.toml",
            "audiomuse-credentials.toml", "config.toml")
        fun read(name: String): ByteArray {
            val descriptor = instrumentation.uiAutomation.executeShellCommand("cat $stage/$name")
            return ParcelFileDescriptor.AutoCloseInputStream(descriptor).use { it.readBytes() }
        }
        val checksums = read("manifest").decodeToString().lines()
        require(checksums.size == files.size)
        val pending = mutableListOf<Pair<File, File>>()
        try {
            for ((name, checksum) in files.zip(checksums)) {
                if (checksum == "-") {
                    require(name != "config.toml")
                    continue
                }
                val data = read(name)
                val digest = MessageDigest.getInstance("SHA-256").digest(data)
                require(digest.joinToString("") { "%02x".format(it) } == checksum)
                val base = root.resolve(if (name == "config.toml") "config" else "data")
                val parent = base.resolve("presa").takeIf { it.exists() }
                    ?: base.resolve("textamp").takeIf { it.isDirectory } ?: base.resolve("presa")
                parent.mkdirs()
                val target = parent.resolve(name)
                if (target.exists()) {
                    check(target.readBytes().contentEquals(data)) { "Existing phone setup differs. Import stopped." }
                    continue
                }
                val temp = File.createTempFile(".setup-", null, parent)
                pending.add(temp to target)
                temp.outputStream().use {
                    it.write(data)
                    it.fd.sync()
                }
                check(temp.readBytes().contentEquals(data))
                data.fill(0)
            }
            for ((temp, target) in pending) Files.move(temp.toPath(), target.toPath())
        } finally {
            for ((temp, _) in pending) temp.delete()
        }
    }
}

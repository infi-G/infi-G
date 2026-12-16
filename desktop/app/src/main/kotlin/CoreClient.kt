// Blocking JSON client for the frozen #32 C-ABI (core/src/ffi.rs):
// exactly five exports — infi_g_open / infi_g_call / infi_g_poll /
// infi_g_free_string / infi_g_close. All UI state in AppModel goes
// through this class; there is no mock backend.

import com.sun.jna.Library
import com.sun.jna.Native
import com.sun.jna.Pointer
import java.io.File

interface NativeCoreAbi : Library {
    fun infi_g_open(configJson: String): Pointer?
    fun infi_g_call(handle: Pointer, requestJson: String): Pointer?
    fun infi_g_poll(handle: Pointer): Pointer?
    fun infi_g_free_string(ptr: Pointer)
    fun infi_g_close(handle: Pointer)
}

class CoreCallException(message: String) : Exception(message)

class CoreClient(val baseDir: File) {
    private var lib: NativeCoreAbi? = null
    private var handle: Pointer? = null

    val isOpen: Boolean get() = handle != null

    @Synchronized
    fun open() {
        if (handle != null) return
        // JNA encodes Java Strings with the platform charset unless told
        // otherwise; the ABI is UTF-8 JSON.
        System.setProperty("jna.encoding", "UTF-8")
        val library = loadLibrary()
        val dataDir = File(baseDir, "data").apply { mkdirs() }
        val logDir = File(baseDir, "logs").apply { mkdirs() }
        val config = toJson(
            mapOf("data_dir" to dataDir.absolutePath, "log_dir" to logDir.absolutePath),
        )
        val opened = library.infi_g_open(config)
            ?: throw CoreCallException("infi_g_open returned null")
        lib = library
        handle = opened
    }

    private fun loadLibrary(): NativeCoreAbi {
        val direct = runCatching { Native.load("infi_g_core", NativeCoreAbi::class.java) }.getOrNull()
        if (direct != null) return direct
        val names = listOf("infi_g_core.dll", "libinfi_g_core.so", "libinfi_g_core.dylib")
        val ud = System.getProperty("user.dir")
        val dirs = buildList {
            System.getenv("INFI_G_CORE_LIB")?.let { add(it) }
            System.getProperty("jna.library.path")?.let { add(it) }
            add("$ud/../target/debug")
            add("$ud/target/debug")
            add("$ud/../../target/debug")
            add("$ud")
        }
        for (dir in dirs) {
            for (name in names) {
                val f = File(dir, name)
                if (f.isFile) {
                    val lib = Native.load(f.absolutePath, NativeCoreAbi::class.java)
                    System.setProperty("jna.library.path", f.parentFile.absolutePath)
                    return lib
                }
            }
        }
        throw UnsatisfiedLinkError(
            "infi_g_core not found (set INFI_G_CORE_LIB or -Djna.library.path; looked in: $dirs)",
        )
    }

    fun call(cmd: String, args: Map<String, Any?> = emptyMap()): J {
        val h = handle ?: throw CoreCallException("core not open")
        val l = lib ?: throw CoreCallException("core not open")
        val request = toJson(mapOf("cmd" to cmd, "args" to args))
        val ptr = l.infi_g_call(h, request) ?: throw CoreCallException("$cmd: null reply")
        val text = try {
            ptr.getString(0, "UTF-8")
        } finally {
            l.infi_g_free_string(ptr)
        }
        val reply = parseJson(text).obj() ?: throw CoreCallException("$cmd: bad reply")
        if (reply["ok"].bool() != true) {
            throw CoreCallException("$cmd: " + (reply["error"].str() ?: "unknown error"))
        }
        return reply["result"] ?: J.Null
    }

    fun poll(): List<J> {
        val h = handle ?: return emptyList()
        val l = lib ?: return emptyList()
        val ptr = l.infi_g_poll(h) ?: return emptyList()
        val text = try {
            ptr.getString(0, "UTF-8")
        } finally {
            l.infi_g_free_string(ptr)
        }
        return parseJson(text).arr()?.items ?: emptyList()
    }

    @Synchronized
    fun close() {
        val h = handle
        val l = lib
        handle = null
        lib = null
        if (h != null && l != null) runCatching { l.infi_g_close(h) }
    }
}

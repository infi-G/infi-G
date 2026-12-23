// Real artwork loading: YouTube Music thumbnails over HTTPS, decoded
// with the JDK, cached in memory, and mined for the two-colour palette
// that tints the mesh background on track change (Riff behaviour).

import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.toComposeImageBitmap
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import java.awt.image.BufferedImage
import java.io.File
import java.net.HttpURLConnection
import java.net.URI
import java.security.MessageDigest
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicInteger

object Artwork {
    private val cache = ConcurrentHashMap<String, ImageBitmap>()
    private val failed = ConcurrentHashMap.newKeySet<String>()
    private val palettes = ConcurrentHashMap<String, Pair<Color, Color>>()
    private val locks = ConcurrentHashMap<String, Any>()

    // Covers are cached on disk under ~/.infi-g/data/cache/covers so a cover
    // fetched once is reused after restart and never downloaded again.
    private const val MEMORY_MAX = 96
    private const val DISK_MAX_FILES = 1500
    private const val DISK_MAX_BYTES = 512L * 1024 * 1024
    private val diskDir: File by lazy {
        File(File(File(File(System.getProperty("user.home"), ".infi-g"), "data"), "cache"), "covers")
    }
    private val diskCount = AtomicInteger(-1)

    fun cached(url: String): ImageBitmap? = cache[url]

    fun isFailed(url: String?): Boolean = url != null && failed.contains(url)

    private fun isLocal(url: String): Boolean =
        !(url.startsWith("http://") || url.startsWith("https://"))

    private fun diskFile(url: String): File {
        val digest = MessageDigest.getInstance("SHA-256").digest(url.toByteArray(Charsets.UTF_8))
        val name = digest.joinToString("") { "%02x".format(it) } + ".img"
        return File(diskDir, name)
    }

    private fun readDisk(url: String): ByteArray? {
        val file = diskFile(url)
        if (!file.isFile || file.length() == 0L) return null
        val bytes = runCatching { file.readBytes() }.getOrNull() ?: return null
        runCatching { file.setLastModified(System.currentTimeMillis()) }
        return bytes
    }

    private fun writeDisk(url: String, bytes: ByteArray) {
        runCatching {
            if (!diskDir.isDirectory && !diskDir.mkdirs()) return
            val target = diskFile(url)
            val tmp = File(diskDir, target.name + "." + System.nanoTime() + ".tmp")
            tmp.writeBytes(bytes)
            if (target.exists()) target.delete()
            if (!tmp.renameTo(target)) {
                target.writeBytes(bytes)
                tmp.delete()
            }
            val count = if (diskCount.get() < 0) {
                (diskDir.listFiles()?.count { it.isFile && it.name.endsWith(".img") } ?: 0) + 1
            } else {
                diskCount.incrementAndGet()
            }
            diskCount.set(count)
            if (count > DISK_MAX_FILES) pruneDisk()
        }
    }

    private fun pruneDisk() {
        runCatching {
            val files = diskDir.listFiles()?.filter { it.isFile && it.name.endsWith(".img") } ?: return
            var total = files.sumOf { it.length() }
            var count = files.size
            val oldestFirst = files.sortedBy { it.lastModified() }
            for (file in oldestFirst) {
                if (total <= DISK_MAX_BYTES && count <= DISK_MAX_FILES * 3 / 4) break
                val len = file.length()
                if (file.delete()) {
                    total -= len
                    count--
                }
            }
            diskCount.set(count)
        }
    }

    private fun fetchNetwork(url: String): ByteArray? = runCatching {
        val conn = URI(url).toURL().openConnection() as HttpURLConnection
        conn.connectTimeout = 8000
        conn.readTimeout = 8000
        conn.setRequestProperty("User-Agent", "Mozilla/5.0 (infi-G desktop)")
        conn.inputStream.use { it.readBytes() }
    }.getOrNull()

    private fun loadImage(url: String): BufferedImage? {
        if (isLocal(url)) {
            val bytes = runCatching {
                val file = if (url.startsWith("file:")) File(URI(url)) else File(url)
                file.readBytes()
            }.getOrNull() ?: return null
            return runCatching { javax.imageio.ImageIO.read(bytes.inputStream()) }.getOrNull()
        }

        val fromDisk = readDisk(url)
        if (fromDisk != null) {
            val img = runCatching { javax.imageio.ImageIO.read(fromDisk.inputStream()) }.getOrNull()
            if (img != null) return img
            runCatching { diskFile(url).delete() }
        }

        val fetched = fetchNetwork(url) ?: return null
        val img = runCatching { javax.imageio.ImageIO.read(fetched.inputStream()) }.getOrNull() ?: return null
        writeDisk(url, fetched)
        return img
    }

    suspend fun load(url: String): ImageBitmap? {
        cache[url]?.let { return it }
        if (failed.contains(url)) return null
        return withContext(Dispatchers.IO) {
            val lock = locks.computeIfAbsent(url) { Any() }
            synchronized(lock) {
                cache[url]?.let { return@synchronized it }
                if (failed.contains(url)) return@synchronized null
                val img = loadImage(url)
                if (img == null) {
                    failed.add(url)
                    return@synchronized null
                }
                val bmp = img.toComposeImageBitmap()
                if (cache.size >= MEMORY_MAX) cache.clear()
                cache[url] = bmp
                palettes[url] = extractPalette(img)
                bmp
            }
        }
    }

    suspend fun paletteFor(url: String?): Pair<Color, Color>? {
        if (url == null) return null
        palettes[url]?.let { return it }
        load(url)
        return palettes[url]
    }

    private fun extractPalette(img: BufferedImage): Pair<Color, Color> {
        val w = 32
        val h = 32
        val scaled = BufferedImage(w, h, BufferedImage.TYPE_INT_RGB)
        scaled.createGraphics().apply { drawImage(img, 0, 0, w, h, null); dispose() }
        val buckets = HashMap<Int, Int>()
        var sumR = 0
        var sumG = 0
        var sumB = 0
        var n = 0
        for (y in 0 until h) for (x in 0 until w) {
            val rgb = scaled.getRGB(x, y)
            val r = (rgb shr 16) and 0xFF
            val g = (rgb shr 8) and 0xFF
            val b = rgb and 0xFF
            sumR += r; sumG += g; sumB += b; n++
            if (maxOf(r, g, b) < 32) continue
            val key = ((r shr 5) shl 6) or ((g shr 5) shl 3) or (b shr 5)
            buckets[key] = (buckets[key] ?: 0) + 1
        }
        val avg = Color(sumR / (n * 255f), sumG / (n * 255f), sumB / (n * 255f))
        fun bucketColor(key: Int): Color {
            val r = ((key shr 6) and 7) * 36 + 18
            val g = ((key shr 3) and 7) * 36 + 18
            val b = (key and 7) * 36 + 18
            return Color(r / 255f, g / 255f, b / 255f)
        }
        val top = buckets.entries.sortedByDescending { it.value }.take(8).map { bucketColor(it.key) }
        val first = top.firstOrNull()?.let { c ->
            if (c.red + c.green + c.blue > 0.30f) c else avg
        } ?: avg
        val second = top.drop(1).maxByOrNull { c ->
            val dr = c.red - first.red
            val dg = c.green - first.green
            val db = c.blue - first.blue
            dr * dr + dg * dg + db * db
        } ?: first
        return first to second
    }
}

@Composable
fun rememberArtwork(url: String?): ImageBitmap? {
    var bitmap by remember(url) { mutableStateOf(url?.let { Artwork.cached(it) }) }
    LaunchedEffect(url) {
        if (url != null && bitmap == null) bitmap = Artwork.load(url)
    }
    return bitmap
}

// Riff 0.8.2 upgradeArtworkUrl: rewrite provider CDN thumbnails to a
// requested square size instead of displaying the 100px search version.
private val GOOGLE_SIZE = Regex("=w\\d+-h\\d+[^&?]*")
private val APPLE_SIZE = Regex("/(\\d{2,4})x(\\d{2,4})(bb|cc|sr)?\\.(jpg|jpeg|png|webp)", RegexOption.IGNORE_CASE)
private val DEEZER_SIZE = Regex("/picture/([^/]+)/\\d+x\\d+-", RegexOption.IGNORE_CASE)
private val SOUNDCLOUD_SIZE = Regex("-(?:large|t\\d+x\\d+|crop)\\.(jpg|jpeg|png)", RegexOption.IGNORE_CASE)
private val YTIMG_LOW = Regex("/(?:default|mqdefault|sddefault|hqdefault)\\.jpg", RegexOption.IGNORE_CASE)

/** Upgrade a cover URL to [maxPx] × [maxPx], capped at 2000. */
fun upgradeCoverUrl(url: String?, maxPx: Int = 1500): String? {
    if (url.isNullOrBlank()) return null
    val px = maxPx.coerceIn(300, 2000)
    var out = url.trim()
    if (out.contains("googleusercontent.com") || out.contains("ggpht.com")) {
        if (GOOGLE_SIZE.containsMatchIn(out)) out = GOOGLE_SIZE.replace(out, "=w$px-h$px-l90-rj")
    }
    if (APPLE_SIZE.containsMatchIn(out)) {
        out = APPLE_SIZE.replace(out) { m ->
            val ext = m.groupValues[4].lowercase()
            val mode = m.groupValues[3].ifBlank { "bb" }
            "/${px}x${px}$mode.$ext"
        }
    }
    if (DEEZER_SIZE.containsMatchIn(out)) {
        out = DEEZER_SIZE.replace(out) { m -> "/picture/${m.groupValues[1]}/${px}x$px-" }
    }
    if (SOUNDCLOUD_SIZE.containsMatchIn(out)) {
        val scPx = minOf(px, 1080)
        out = SOUNDCLOUD_SIZE.replace(out) { m -> "-t${scPx}x$scPx.${m.groupValues[1].lowercase()}" }
    }
    if (out.contains("i.ytimg.com/vi/") && YTIMG_LOW.containsMatchIn(out)) {
        out = YTIMG_LOW.replace(out, "/maxresdefault.jpg")
    }
    return out
}

/** Per-track cover overrides fetched from Core's metadata chain. */
object CoverArtwork {
    val overrides: MutableMap<String, String> = java.util.concurrent.ConcurrentHashMap() // thread-safe; avoids Compose snapshot creation during composition
}

data class CoverArtworkState(val bitmap: ImageBitmap?, val loading: Boolean)

/** Display artwork at the cover resolution from Settings, preferring an
 *  override fetched for this track. Falls back to the original URL when the
 *  upgraded CDN size is unavailable. [CoverArtworkState.loading] drives the
 *  skeleton shimmer on cover tiles while the image is downloading. */
@Composable
fun rememberCoverArtworkState(url: String?, key: String?, maxPx: Int): CoverArtworkState {
    val source = key?.let { CoverArtwork.overrides[it] } ?: url
    val upgraded = remember(source, maxPx) { upgradeCoverUrl(source, maxPx) }
    var bitmap by remember(upgraded) { mutableStateOf(upgraded?.let { Artwork.cached(it) }) }
    var loading by remember(upgraded) {
        mutableStateOf(upgraded != null && bitmap == null && !Artwork.isFailed(upgraded))
    }
    LaunchedEffect(upgraded, source) {
        if (upgraded == null) {
            bitmap = null
            loading = false
            return@LaunchedEffect
        }
        val cached = Artwork.cached(upgraded)
        if (cached != null) {
            bitmap = cached
            loading = false
            return@LaunchedEffect
        }
        loading = !Artwork.isFailed(upgraded)
        var loaded = Artwork.load(upgraded)
        if (loaded == null && source != null && upgraded != source) {
            loaded = Artwork.load(source)
        }
        bitmap = loaded
        loading = false
    }
    return CoverArtworkState(bitmap, loading)
}

@Composable
fun rememberCoverArtwork(url: String?, key: String?, maxPx: Int): ImageBitmap? =
    rememberCoverArtworkState(url, key, maxPx).bitmap

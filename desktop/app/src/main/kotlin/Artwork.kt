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
import java.net.HttpURLConnection
import java.net.URI
import java.util.concurrent.ConcurrentHashMap

object Artwork {
    private val cache = ConcurrentHashMap<String, ImageBitmap>()
    private val failed = ConcurrentHashMap.newKeySet<String>()
    private val palettes = ConcurrentHashMap<String, Pair<Color, Color>>()

    fun cached(url: String): ImageBitmap? = cache[url]

    suspend fun load(url: String): ImageBitmap? {
        cache[url]?.let { return it }
        if (failed.contains(url)) return null
        return withContext(Dispatchers.IO) {
            runCatching {
                val bytes = if (url.startsWith("http://") || url.startsWith("https://")) {
                    val conn = URI(url).toURL().openConnection() as HttpURLConnection
                    conn.connectTimeout = 8000
                    conn.readTimeout = 8000
                    conn.setRequestProperty("User-Agent", "Mozilla/5.0 (infi-G desktop)")
                    conn.inputStream.use { it.readBytes() }
                } else {
                    val file = if (url.startsWith("file:")) java.io.File(java.net.URI(url)) else java.io.File(url)
                    file.readBytes()
                }
                val img = javax.imageio.ImageIO.read(bytes.inputStream()) ?: error("decode failed")
                val bmp = img.toComposeImageBitmap()
                cache[url] = bmp
                palettes[url] = extractPalette(img)
                bmp
            }.getOrElse {
                failed.add(url)
                null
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

// Minimal JSON reader/writer for the #32 JSON-over-C-ABI binding.
// No dependencies (desktop build adds no Gradle deps beyond Compose/JNA).

sealed class J {
    data class Obj(val fields: Map<String, J>) : J() {
        operator fun get(key: String): J? = fields[key]
    }
    data class Arr(val items: List<J>) : J() {
        operator fun get(index: Int): J? = items.getOrNull(index)
    }
    data class Str(val value: String) : J()
    data class Num(val value: Double) : J()
    data class Bool(val value: Boolean) : J()
    object Null : J()
}

fun J?.obj(): J.Obj? = this as? J.Obj
fun J?.arr(): J.Arr? = this as? J.Arr
fun J?.str(): String? = (this as? J.Str)?.value
fun J?.num(): Double? = (this as? J.Num)?.value
fun J?.long(): Long? = (this as? J.Num)?.value?.toLong()
fun J?.int(): Int? = (this as? J.Num)?.value?.toInt()
fun J?.bool(): Boolean? = (this as? J.Bool)?.value
fun J?.strList(): List<String> = (this as? J.Arr)?.items?.mapNotNull { it.str() } ?: emptyList()

/** Parse JSON text; throws IllegalArgumentException on malformed input. */
fun parseJson(text: String): J {
    val p = Parser(text)
    val value = p.parseValue()
    p.skipWs()
    require(p.pos >= text.length) { "trailing data at ${p.pos}" }
    return value
}

private class Parser(private val s: String) {
    var pos = 0
    fun skipWs() { while (pos < s.length && s[pos].isWhitespace()) pos++ }

    fun parseValue(): J {
        skipWs()
        require(pos < s.length) { "unexpected end of JSON" }
        return when (val c = s[pos]) {
            '{' -> parseObj()
            '[' -> parseArr()
            '"' -> J.Str(parseString())
            't' -> literal("true", J.Bool(true))
            'f' -> literal("false", J.Bool(false))
            'n' -> literal("null", J.Null)
            else -> {
                if (c == '-' || c.isDigit()) parseNumber() else error("unexpected '$c' at $pos")
            }
        }
    }

    private fun literal(word: String, value: J): J {
        require(s.startsWith(word, pos)) { "expected $word at $pos" }
        pos += word.length
        return value
    }

    private fun parseObj(): J {
        pos++ // {
        val map = LinkedHashMap<String, J>()
        skipWs()
        if (pos < s.length && s[pos] == '}') { pos++; return J.Obj(map) }
        while (true) {
            skipWs()
            require(pos < s.length && s[pos] == '"') { "expected key at $pos" }
            val key = parseString()
            skipWs(); require(pos < s.length && s[pos] == ':') { "expected ':' at $pos" }; pos++
            map[key] = parseValue()
            skipWs()
            require(pos < s.length) { "unterminated object" }
            when (s[pos]) {
                ',' -> pos++
                '}' -> { pos++; return J.Obj(map) }
                else -> error("expected ',' or '}' at $pos")
            }
        }
    }

    private fun parseArr(): J {
        pos++ // [
        val items = ArrayList<J>()
        skipWs()
        if (pos < s.length && s[pos] == ']') { pos++; return J.Arr(items) }
        while (true) {
            items.add(parseValue())
            skipWs()
            require(pos < s.length) { "unterminated array" }
            when (s[pos]) {
                ',' -> pos++
                ']' -> { pos++; return J.Arr(items) }
                else -> error("expected ',' or ']' at $pos")
            }
        }
    }

    private fun parseString(): String {
        pos++ // opening quote
        val sb = StringBuilder()
        while (pos < s.length) {
            val c = s[pos++]
            when (c) {
                '"' -> return sb.toString()
                '\\' -> {
                    require(pos < s.length) { "unterminated escape" }
                    when (val e = s[pos++]) {
                        '"' -> sb.append('"')
                        '\\' -> sb.append('\\')
                        '/' -> sb.append('/')
                        'b' -> sb.append('\b')
                        'f' -> sb.append('\u000C')
                        'n' -> sb.append('\n')
                        'r' -> sb.append('\r')
                        't' -> sb.append('\t')
                        'u' -> {
                            require(pos + 4 <= s.length) { "bad \\u escape" }
                            sb.append(s.substring(pos, pos + 4).toInt(16).toChar())
                            pos += 4
                        }
                        else -> error("bad escape \\$e")
                    }
                }
                else -> sb.append(c)
            }
        }
        error("unterminated string")
    }

    private fun parseNumber(): J {
        val start = pos
        if (s[pos] == '-') pos++
        while (pos < s.length && (s[pos].isDigit() || s[pos] in ".eE+-")) pos++
        return J.Num(s.substring(start, pos).toDouble())
    }
}

/** Quote a Kotlin string as a JSON string literal. */
fun jq(value: String): String {
    val sb = StringBuilder("\"")
    for (ch in value) {
        when (ch) {
            '"' -> sb.append("\\\"")
            '\\' -> sb.append("\\\\")
            '\n' -> sb.append("\\n")
            '\r' -> sb.append("\\r")
            '\t' -> sb.append("\\t")
            else -> if (ch < ' ') sb.append("\\u%04x".format(ch.code)) else sb.append(ch)
        }
    }
    return sb.append('"').toString()
}

/** Serialize Kotlin values (String, Number, Boolean, null, List, Map, raw) to JSON. */
fun toJson(value: Any?): String = when (value) {
    null -> "null"
    is String -> jq(value)
    is Boolean -> value.toString()
    is Number -> {
        val d = value.toDouble()
        if (d == Math.floor(d) && !d.isInfinite() && Math.abs(d) < 1e15) d.toLong().toString() else d.toString()
    }
    is J -> when (value) {
        is J.Null -> "null"
        is J.Bool -> value.value.toString()
        is J.Num -> toJson(value.value)
        is J.Str -> jq(value.value)
        is J.Arr -> value.items.joinToString(",", "[", "]") { toJson(it) }
        is J.Obj -> value.fields.entries.joinToString(",", "{", "}") { (k, v) -> jq(k) + ":" + toJson(v) }
    }
    is Map<*, *> -> value.entries.joinToString(",", "{", "}") { (k, v) -> jq(k.toString()) + ":" + toJson(v) }
    is Iterable<*> -> value.joinToString(",", "[", "]") { toJson(it) }
    else -> jq(value.toString())
}

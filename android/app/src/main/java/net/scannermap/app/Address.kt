package net.scannermap.app

import java.net.URI

/** What to try for an address as people type it, best first. Empty when it can't be one. */
fun addressesFor(typed: String): List<String> {
    val text = typed.trim().trimEnd('/')
    if (text.isEmpty() || text.endsWith(':') || text.any { it.isWhitespace() }) return emptyList()
    val scheme = Regex("^([a-zA-Z][a-zA-Z0-9+.-]*)://").find(text)?.groupValues?.get(1)?.lowercase()
    if (scheme != null && scheme != "http" && scheme != "https") return emptyList()
    val tries = when {
        scheme != null -> listOf(text)
        isAtHome(hostOf("http://$text").orEmpty()) -> listOf("http://$text", "https://$text")
        else -> listOf("https://$text", "http://$text")
    }
    return tries.mapNotNull(::originOf)
}
fun originOf(url: String): String? = runCatching {
    val u = URI(url)
    val host = u.host?.lowercase() ?: return null
    val scheme = u.scheme.lowercase()
    val port = if (u.port == -1 || u.port == (if (scheme == "https") 443 else 80)) "" else ":${u.port}"
    if (scheme != "http" && scheme != "https") null else "$scheme://$host$port"
}.getOrNull()
fun hostOf(url: String): String? = runCatching { URI(url).host?.lowercase() }.getOrNull()

/** On the person's own network, where doing without https is normal. */
fun isAtHome(host: String): Boolean {
    if (host == "localhost" || host.endsWith(".local") || host.endsWith(".lan") || host.endsWith(".home.arpa") || ('.' !in host && ':' !in host && host.isNotEmpty())) return true
    val n = host.split('.').map { it.toIntOrNull() ?: return false }
    if (n.size != 4 || n.any { it !in 0..255 }) return false
    return n[0] == 10 || n[0] == 127 || (n[0] == 192 && n[1] == 168) || (n[0] == 172 && n[1] in 16..31) || (n[0] == 100 && n[1] in 64..127)
}
/** A page of the site that a notification may open: never another site. */
fun safePath(path: String?): String? = path?.takeIf { it.startsWith("/") && !it.startsWith("//") && '\\' !in it }

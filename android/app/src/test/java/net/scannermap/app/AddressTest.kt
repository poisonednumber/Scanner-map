package net.scannermap.app

import org.junit.Assert.*
import org.junit.Test

class AddressTest {
    @Test fun `takes addresses the way people type them`() {
        assertEquals(listOf("https://scanner.example.com", "http://scanner.example.com"), addressesFor(" Scanner.example.com/ "))
        assertEquals(listOf("https://scanner.example.com"), addressesFor("https://scanner.example.com/board?x=1"))
        assertEquals("http://192.168.1.5:3000", addressesFor("192.168.1.5:3000").first())
        assertEquals("http://server:3000", addressesFor("server:3000").first())
    }
    @Test fun `refuses what isn't a web address`() {
        for (bad in listOf("", "two words", "javascript://x", "file:///etc", "https://")) assertTrue(bad, addressesFor(bad).isEmpty())
    }
    @Test fun `knows a home network`() {
        for (h in listOf("10.0.0.4", "192.168.0.2", "172.20.1.1", "100.100.1.1", "nas.local", "server")) assertTrue(h, isAtHome(h))
        for (p in listOf("8.8.8.8", "172.32.0.1", "example.com", "10.evil.com", "")) assertFalse(p, isAtHome(p))
    }
    @Test fun `a notification only ever opens a page of the site`() {
        assertEquals("/board/5", safePath("/board/5"))
        for (bad in listOf("//evil.com", "https://evil.com", "/\\evil.com", null)) assertNull(safePath(bad))
    }
}

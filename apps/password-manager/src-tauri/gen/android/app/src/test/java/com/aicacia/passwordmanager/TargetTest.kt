package com.aicacia.passwordmanager

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class TargetTest {
    @Test fun browserOriginNeedsChromeAndItsSigner() {
        val origin = "https://example.org"
        assertEquals(origin, verifiedTarget(CHROME, CERT, origin))
        assertNull(verifiedTarget("other", CERT, origin))
        assertNull(verifiedTarget(CHROME, "other", origin))
        assertNull(verifiedTarget(CHROME, CERT, "http://example.org"))
        assertNull(verifiedTarget(CHROME, CERT, "https://example.org@other.org"))
    }

    @Test fun nativeTargetIncludesTheSigningCertificate() {
        assertEquals("androidapp://org.example/ab01", verifiedTarget("org.example","AB:01",null))
    }
}

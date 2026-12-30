package com.aicacia.passwordmanager

import java.net.URI
import java.security.MessageDigest

const val CHROME = "com.android.chrome"
const val CERT = "F0:FD:6C:5B:41:0F:25:CB:25:C3:B5:33:46:C8:97:2F:AE:30:F8:EE:74:11:DF:91:04:80:AD:6B:2D:60:DB:83"

fun fingerprint(bytes: ByteArray) = MessageDigest.getInstance("SHA-256").digest(bytes)
    .joinToString(":") { "%02X".format(it) }

fun verifiedTarget(pkg: String, signer: String, origin: String?): String? {
    if (origin == null) return "androidapp://$pkg/" + signer.replace(":", "").lowercase()
    if (pkg != CHROME || signer != CERT) return null
    val url = runCatching { URI(origin) }.getOrNull() ?: return null
    if (url.scheme != "https" || url.host == null || url.userInfo != null || url.port !in listOf(-1,443)) return null
    return "https://" + url.host.lowercase()
}

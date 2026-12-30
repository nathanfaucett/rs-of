package com.aicacia.passwordmanager

import android.app.PendingIntent
import android.content.Intent
import android.os.CancellationSignal
import android.os.OutcomeReceiver
import androidx.annotation.RequiresApi
import androidx.credentials.*
import androidx.credentials.exceptions.*
import androidx.credentials.provider.*
import java.util.UUID

@RequiresApi(34)
class LoginCredentialService : CredentialProviderService() {
    override fun onBeginGetCredentialRequest(request: BeginGetCredentialRequest, cancellationSignal: CancellationSignal, callback: OutcomeReceiver<BeginGetCredentialResponse, GetCredentialException>) {
        val builder = BeginGetCredentialResponse.Builder()
        val option = request.beginGetCredentialOptions.filterIsInstance<BeginGetPasswordOption>().firstOrNull()
        if (option != null && dataDir.resolve("autofill.json").exists()) {
            val intent = Intent(this, UnlockActivity::class.java).setAction(UUID.randomUUID().toString())
            val pending = PendingIntent.getActivity(this, 0, intent, PendingIntent.FLAG_MUTABLE or PendingIntent.FLAG_ONE_SHOT)
            builder.addCredentialEntry(PasswordCredentialEntry(this, "Unlock Password Manager", pending, option))
        }
        if (!cancellationSignal.isCanceled) callback.onResult(builder.build())
    }

    override fun onBeginCreateCredentialRequest(request: BeginCreateCredentialRequest, cancellationSignal: CancellationSignal, callback: OutcomeReceiver<BeginCreateCredentialResponse, CreateCredentialException>) =
        callback.onResult(BeginCreateCredentialResponse.Builder().build())

    override fun onClearCredentialStateRequest(request: ProviderClearCredentialStateRequest, cancellationSignal: CancellationSignal, callback: OutcomeReceiver<Void?, ClearCredentialException>) = callback.onResult(null)
}

@RequiresApi(34)
fun credentialTarget(intent: Intent): String? {
    val request = PendingIntentHandler.retrieveProviderGetCredentialRequest(intent) ?: return null
    if (request.credentialOptions.none { it is GetPasswordOption }) return null
    val app = request.callingAppInfo
    val cert = app.signingInfo.apkContentsSigners.singleOrNull() ?: return null
    val allow = """{"apps":[{"type":"android","info":{"package_name":"$CHROME","signatures":[{"build":"release","cert_fingerprint_sha256":"$CERT"}]}}]}"""
    val origin = if (app.isOriginPopulated()) app.getOrigin(allow) ?: return null else null
    return verifiedTarget(app.packageName, fingerprint(cert.toByteArray()), origin)
}

@RequiresApi(34)
fun credentialResult(username: String, password: String) = Intent().apply {
    PendingIntentHandler.setGetCredentialResponse(this, GetCredentialResponse(PasswordCredential(username, password)))
}

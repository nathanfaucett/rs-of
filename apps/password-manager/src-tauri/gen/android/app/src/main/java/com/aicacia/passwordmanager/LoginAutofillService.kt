package com.aicacia.passwordmanager

import android.app.PendingIntent
import android.app.assist.AssistStructure.ViewNode
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.CancellationSignal
import android.service.autofill.*
import android.view.autofill.AutofillId
import android.view.autofill.AutofillManager
import android.view.autofill.AutofillValue
import android.widget.RemoteViews
import androidx.annotation.RequiresApi
import java.util.UUID

private fun Context.label() = RemoteViews(packageName, android.R.layout.simple_list_item_1).apply {
    setTextViewText(android.R.id.text1, "Unlock Password Manager")
}

@RequiresApi(28)
class LoginAutofillService : AutofillService() {
    override fun onSaveRequest(request: SaveRequest, callback: SaveCallback) = callback.onFailure("Read only")

    override fun onFillRequest(request: FillRequest, signal: CancellationSignal, callback: FillCallback) {
        val result = runCatching { response(request) }.getOrNull()
        if (!signal.isCanceled) callback.onSuccess(result)
    }

    private fun response(request: FillRequest): FillResponse? {
        val structure = request.fillContexts.last().structure
        val pkg = structure.activityComponent.packageName
        val cert = packageManager.getPackageInfo(pkg, PackageManager.GET_SIGNING_CERTIFICATES)
            .signingInfo?.apkContentsSigners?.singleOrNull() ?: return null
        val signer = fingerprint(cert.toByteArray())
        val fields = mutableMapOf<String, AutofillId>()
        val origins = mutableSetOf<String?>()
        fun visit(node: ViewNode, parent: String?) {
            val origin = node.webDomain?.let { "${node.webScheme}://$it" } ?: parent
            val hints = node.autofillHints.orEmpty().toList() + node.htmlInfo?.attributes.orEmpty()
                .filter { it.first == "autocomplete" || it.first == "type" }.map { it.second }
            val field = when {
                hints.any { it == "password" || it == "current-password" } -> "password"
                hints.any { it in listOf("username","emailAddress","email") } -> "username"
                else -> null
            }
            if (field != null && node.autofillId != null) {
                require(fields.put(field, node.autofillId!!) == null)
                origins.add(origin)
            }
            repeat(node.childCount) { visit(node.getChildAt(it), origin) }
        }
        repeat(structure.windowNodeCount) { visit(structure.getWindowNodeAt(it).rootViewNode, null) }
        if ("password" !in fields || origins.size != 1) return null
        val target = verifiedTarget(pkg, signer, origins.single()) ?: return null
        val intent = Intent(this, UnlockActivity::class.java).setAction(UUID.randomUUID().toString())
            .putExtra("target", target)
        fields.forEach { (key,id) -> intent.putExtra(key,id) }
        val pending = PendingIntent.getActivity(this, 0, intent, PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_ONE_SHOT)
        val dataset = Dataset.Builder(label()).setAuthentication(pending.intentSender)
        fields.values.forEach { dataset.setValue(it, null) }
        return FillResponse.Builder().addDataset(dataset.build()).build()
    }
}

@RequiresApi(28)
fun Context.fillResult(request: Intent, username: String, password: String): Intent {
    val dataset = Dataset.Builder(label())
    for ((key,value) in mapOf("username" to username,"password" to password)) {
        request.getParcelableExtra<AutofillId>(key)?.let { dataset.setValue(it, AutofillValue.forText(value)) }
    }
    return Intent().putExtra(AutofillManager.EXTRA_AUTHENTICATION_RESULT, dataset.build())
}

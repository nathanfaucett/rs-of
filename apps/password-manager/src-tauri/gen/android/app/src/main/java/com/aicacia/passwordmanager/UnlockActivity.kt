package com.aicacia.passwordmanager

import android.app.Activity
import android.os.Build
import android.os.Bundle
import android.text.InputType
import android.view.View
import android.view.WindowManager
import android.widget.*
import org.json.JSONArray
import org.json.JSONObject
import kotlin.concurrent.thread

class UnlockActivity : Activity() {
    private external fun query(path: String, password: String, target: String, selection: String): String?

    override fun onCreate(state: Bundle?) {
        super.onCreate(state)
        setResult(RESULT_CANCELED)
        window.addFlags(WindowManager.LayoutParams.FLAG_SECURE)
        val form = intent.getStringExtra("target")
        val target = form ?: if (Build.VERSION.SDK_INT >= 34) runCatching { credentialTarget(intent) }.getOrNull() else null
        if (target == null || Build.VERSION.SDK_INT < 28) return finish()
        System.loadLibrary("password_manager_lib")
        val panel = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(48,64,48,48)
            importantForAutofill = View.IMPORTANT_FOR_AUTOFILL_NO_EXCLUDE_DESCENDANTS
        }
        setContentView(ScrollView(this).apply { addView(panel) })
        panel.addView(TextView(this).apply { text = "Fill login for $target" })
        val input = EditText(this).apply {
            hint = "Master password"
            inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_PASSWORD
            isSaveEnabled = false
        }
        panel.addView(input)
        fun load(password: String, token: String, done: (String) -> Unit) {
            thread {
                val result = query(dataDir.resolve("autofill.json").path, password, target, token)
                runOnUiThread {
                    if (!isFinishing && !isDestroyed) {
                        if (result == null) {
                            Toast.makeText(this, "Cannot unlock saved logins", Toast.LENGTH_SHORT).show()
                            finish()
                        } else done(result)
                    }
                }
            }
        }
        panel.addView(Button(this).apply {
            text = "Unlock"
            setOnClickListener {
                val master = input.text.toString()
                input.text.clear()
                isEnabled = false
                load(master, "") { json ->
                    panel.removeViews(1,2)
                    val choices = JSONArray(json)
                    if (choices.length() == 0) panel.addView(TextView(context).apply { text = "No matching logins" })
                    repeat(choices.length()) { i ->
                        val choice = choices.getJSONObject(i)
                        panel.addView(Button(context).apply {
                            text = choice.getString("username")
                            setOnClickListener {
                                panel.removeAllViews()
                                load(master, choice.getString("selection")) { raw ->
                                    val login = JSONObject(raw)
                                    val name = login.getString("username")
                                    val secret = login.getString("password")
                                    val response = if (form != null) fillResult(intent,name,secret)
                                        else if (Build.VERSION.SDK_INT >= 34) credentialResult(name,secret) else return@load
                                    setResult(RESULT_OK,response)
                                    finish()
                                }
                            }
                        })
                    }
                }
            }
        })
        panel.addView(Button(this).apply { text = "Cancel"; setOnClickListener { finish() } })
    }

    override fun onStop() {
        super.onStop()
        finish()
    }
}

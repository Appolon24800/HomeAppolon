package dev.appolon.homelab

import android.annotation.SuppressLint
import android.app.Activity
import android.os.Build
import android.os.CancellationSignal
import android.util.Log
import androidx.credentials.CredentialManager
import androidx.credentials.CredentialManagerCallback
import androidx.credentials.GetCredentialRequest
import androidx.credentials.GetCredentialResponse
import androidx.credentials.GetPublicKeyCredentialOption
import androidx.credentials.PublicKeyCredential
import androidx.credentials.exceptions.GetCredentialCancellationException
import androidx.credentials.exceptions.GetCredentialException

/**
 * Asks the user's passkey app, such as Bitwarden, to sign for the address of Pocket ID. The app
 * speaks for a web address here, as a browser does, because Pocket ID accepts no other origin. The
 * passkey app decides whether it trusts this app with that. Main thread only.
 */
internal object Passkeys {
    /** Before the answer of the passkey app. Rust reads the same words. */
    private const val SIGNED = "signed\n"
    private const val CANCELLED = "cancelled"

    private var open: Pair<Long, CancellationSignal>? = null

    /** Answers with nothing when no passkey app can do it, and Rust then takes the browser. */
    @SuppressLint("PublicKeyCredential")
    fun get(activity: Activity?, token: Long, origin: String, request: String, hash: ByteArray) {
        // Only from Android 14 on do passkey apps of the user's choice take part.
        if (activity == null || Build.VERSION.SDK_INT < Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            return Native.answer(token, null)
        }
        val signal = CancellationSignal()
        open?.second?.cancel()
        open = token to signal
        CredentialManager.create(activity).getCredentialAsync(
            activity,
            GetCredentialRequest(listOf(GetPublicKeyCredentialOption(request, hash)), origin),
            signal,
            activity.mainExecutor,
            object : CredentialManagerCallback<GetCredentialResponse, GetCredentialException> {
                override fun onResult(result: GetCredentialResponse) {
                    val key = result.credential as? PublicKeyCredential
                    end(token, key?.let { SIGNED + it.authenticationResponseJson })
                }

                override fun onError(e: GetCredentialException) {
                    Log.w(Native.TAG, "no passkey: ${e.type.substringAfterLast('.')}")
                    end(token, if (e is GetCredentialCancellationException) CANCELLED else null)
                }
            },
        )
    }

    /** Rust no longer waits. */
    fun stop(token: Long) {
        open?.takeIf { it.first == token }?.second?.cancel()
    }

    private fun end(token: Long, answer: String?) {
        if (open?.first == token) open = null
        Native.answer(token, answer)
    }
}

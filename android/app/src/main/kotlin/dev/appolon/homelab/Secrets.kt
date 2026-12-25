package dev.appolon.homelab

import android.os.Build
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyPermanentlyInvalidatedException
import android.security.keystore.KeyProperties
import android.util.Log
import java.security.KeyStore
import java.util.Base64
import javax.crypto.AEADBadTagException
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/**
 * AES-256-GCM with keys that stay in the Android Keystore. A sealed value is the IV, then the text.
 *
 * "The key is gone" makes the app forget every stored key, so it is only said when Android is clear
 * about it. The Keystore also fails for a moment, for one early after a restart. Such a failure is
 * tried again, then thrown, and nothing is forgotten.
 */
internal object Secrets {
    private const val STORE = "AndroidKeyStore"
    private const val TRANSFORM = "AES/GCM/NoPadding"
    private const val IV_BYTES = 12

    /** Between tries. Together about two seconds, which the splash screen covers. */
    private val PAUSES_MS = longArrayOf(100, 300, 600, 1_000)

    @Synchronized
    fun seal(alias: String, plain: ByteArray): ByteArray = patiently {
        val cipher = Cipher.getInstance(TRANSFORM)
        try {
            cipher.init(Cipher.ENCRYPT_MODE, key(alias) ?: create(alias))
        } catch (_: KeyPermanentlyInvalidatedException) {
            // The entry is still there and would be found again.
            KeyStore.getInstance(STORE).apply { load(null) }.deleteEntry(alias)
            cipher.init(Cipher.ENCRYPT_MODE, create(alias))
        }
        cipher.iv + cipher.doFinal(plain)
    }

    /** `null` when the key is gone or did not seal this. */
    fun open(alias: String, sealed: ByteArray): ByteArray? {
        if (sealed.size <= IV_BYTES) return null
        return patiently {
            try {
                val key = key(alias) ?: return@patiently null
                val cipher = Cipher.getInstance(TRANSFORM)
                cipher.init(Cipher.DECRYPT_MODE, key, GCMParameterSpec(128, sealed, 0, IV_BYTES))
                cipher.doFinal(sealed, IV_BYTES, sealed.size - IV_BYTES)
            } catch (_: AEADBadTagException) {
                null
            } catch (_: KeyPermanentlyInvalidatedException) {
                null
            }
        }
    }

    /** Tries again after a failure, unless Android says that waiting does not help. */
    private fun <T> patiently(work: () -> T): T {
        for (pause in PAUSES_MS) {
            try {
                return work()
            } catch (error: Exception) {
                Log.w(Native.TAG, "the Keystore failed: ${describe(error)}")
                if (isFinal(error)) throw error
                Thread.sleep(pause)
            }
        }
        return work()
    }

    private fun isFinal(error: Throwable): Boolean =
        Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
            generateSequence(error) { it.cause }.take(8)
                .filterIsInstance<android.security.KeyStoreException>()
                .any { !it.isTransientFailure && it.isSystemError.not() }

    private fun describe(error: Throwable): String =
        generateSequence(error) { it.cause }.take(4).joinToString(", ") { it.javaClass.simpleName }

    /**
     * The key, or `null` when there is none under this name. A failure to look is thrown: Android
     * reports it as `UnrecoverableKeyException`, whatever the reason was.
     */
    private fun key(alias: String): SecretKey? {
        find(alias)?.let { return it }
        // Before Android 12 a Keystore that does not answer looks like one without the key.
        Thread.sleep(PAUSES_MS[0])
        return find(alias)
    }

    private fun find(alias: String): SecretKey? =
        KeyStore.getInstance(STORE).apply { load(null) }.getKey(alias, null) as? SecretKey

    /** Makes a key, in place of any older one under this name. */
    private fun create(alias: String): SecretKey {
        val spec = KeyGenParameterSpec.Builder(
            alias,
            KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT,
        )
            .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
            .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
            .setKeySize(256)
            .build()
        val generator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, STORE)
        generator.init(spec)
        return generator.generateKey()
    }
}

/** The certificates Android trusts, for the TLS of Rust, which reads them from a PEM file. */
internal object SystemRoots {
    /** Leaves out what the user turned off, and what the user installed, as Android does for apps. */
    fun pem(): String {
        val store = KeyStore.getInstance("AndroidCAStore").apply { load(null) }
        val encoder = Base64.getMimeEncoder(64, byteArrayOf('\n'.code.toByte()))
        return store.aliases().asSequence().filter { it.startsWith("system:") }
            .mapNotNull { store.getCertificate(it)?.encoded }
            .joinToString("") {
                "-----BEGIN CERTIFICATE-----\n${encoder.encodeToString(it)}\n-----END CERTIFICATE-----\n"
            }
    }
}

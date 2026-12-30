package com.eman.client.store

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import org.json.JSONArray
import org.json.JSONObject
import java.security.KeyStore
import java.util.UUID
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

data class PairedHostRecord(
    val hostId: String,
    val hostName: String,
    val hostOs: String,
    val addrs: List<String>,
    val port: Int,
    val certSha256: String,
    val deviceToken: String
)

class PairedHostStore(context: Context) {
    private val prefs = context.getSharedPreferences("eman_secure_store", Context.MODE_PRIVATE)
    private val alias = "eman_keystore_aes_key"

    fun getOrCreateDeviceId(): String {
        val existing = prefs.getString("device_id", null)
        if (existing != null) return existing
        val id = UUID.randomUUID().toString()
        prefs.edit().putString("device_id", id).apply()
        return id
    }

    fun listHosts(): List<PairedHostRecord> {
        val enc = prefs.getString("hosts_enc", null) ?: return emptyList()
        return try {
            val json = decrypt(enc)
            val arr = JSONArray(json)
            (0 until arr.length()).map { i ->
                val o = arr.getJSONObject(i)
                val addrArr = o.getJSONArray("addrs")
                val addrs = (0 until addrArr.length()).map { j -> addrArr.getString(j) }
                PairedHostRecord(
                    hostId = o.getString("hostId"),
                    hostName = o.getString("hostName"),
                    hostOs = o.optString("hostOs", "windows"),
                    addrs = addrs,
                    port = o.getInt("port"),
                    certSha256 = o.getString("certSha256"),
                    deviceToken = o.getString("deviceToken")
                )
            }
        } catch (_: Exception) {
            emptyList()
        }
    }

    fun saveHost(record: PairedHostRecord) {
        val list = listHosts().filterNot { it.hostId == record.hostId }.toMutableList()
        list.add(record)
        persist(list)
    }

    fun removeHost(hostId: String) {
        val list = listHosts().filterNot { it.hostId == hostId }
        persist(list)
    }

    private fun persist(list: List<PairedHostRecord>) {
        val arr = JSONArray()
        list.forEach { r ->
            arr.put(JSONObject().apply {
                put("hostId", r.hostId)
                put("hostName", r.hostName)
                put("hostOs", r.hostOs)
                put("addrs", JSONArray(r.addrs))
                put("port", r.port)
                put("certSha256", r.certSha256)
                put("deviceToken", r.deviceToken)
            })
        }
        prefs.edit().putString("hosts_enc", encrypt(arr.toString())).apply()
    }

    private fun getOrCreateKey(): SecretKey {
        val ks = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
        val existing = ks.getKey(alias, null) as? SecretKey
        if (existing != null) return existing
        val kg = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore")
        kg.init(
            KeyGenParameterSpec.Builder(
                alias,
                KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT
            )
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .setKeySize(256)
                .build()
        )
        return kg.generateKey()
    }

    private fun encrypt(plain: String): String {
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.ENCRYPT_MODE, getOrCreateKey())
        val iv = Base64.encodeToString(cipher.iv, Base64.NO_WRAP)
        val ct = Base64.encodeToString(cipher.doFinal(plain.toByteArray(Charsets.UTF_8)), Base64.NO_WRAP)
        return "$iv:$ct"
    }

    private fun decrypt(payload: String): String {
        val parts = payload.split(":")
        require(parts.size == 2)
        val iv = Base64.decode(parts[0], Base64.NO_WRAP)
        val ct = Base64.decode(parts[1], Base64.NO_WRAP)
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.DECRYPT_MODE, getOrCreateKey(), GCMParameterSpec(128, iv))
        return String(cipher.doFinal(ct), Charsets.UTF_8)
    }
}

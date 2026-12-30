package com.eman.client.net

import com.eman.client.proto.EmanProto
import java.net.InetSocketAddress
import java.security.SecureRandom
import java.security.cert.CertificateException
import java.security.cert.X509Certificate
import javax.net.ssl.SSLContext
import javax.net.ssl.SSLSocket
import javax.net.ssl.X509TrustManager

class PinnedSha256TrustManager(private val expectedSha256: String) : X509TrustManager {
    override fun checkClientTrusted(chain: Array<out X509Certificate>?, authType: String?) {
        throw CertificateException("Client auth not supported")
    }

    override fun checkServerTrusted(chain: Array<out X509Certificate>?, authType: String?) {
        if (chain.isNullOrEmpty()) throw CertificateException("Empty server certificate chain")
        val actual = EmanProto.sha256Hex(chain[0].encoded)
        if (!actual.equals(expectedSha256, ignoreCase = true)) {
            throw CertificateException("TLS cert_sha256 mismatch: expected=$expectedSha256 actual=$actual")
        }
    }

    override fun getAcceptedIssuers(): Array<X509Certificate> = emptyArray()
}

object TlsPinning {
    fun connectPinnedTls(
        host: String,
        port: Int,
        expectedCertSha256: String,
        timeoutMs: Int = 3000
    ): SSLSocket {
        val tm = PinnedSha256TrustManager(expectedCertSha256)
        val ctx = SSLContext.getInstance("TLSv1.3")
        ctx.init(null, arrayOf(tm), SecureRandom())
        val sock = ctx.socketFactory.createSocket() as SSLSocket
        sock.enabledProtocols = arrayOf("TLSv1.3")
        sock.connect(InetSocketAddress(host, port), timeoutMs)
        sock.tcpNoDelay = true
        sock.startHandshake()
        return sock
    }
}

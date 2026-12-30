package com.eman.client.mirror

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class AnnexBKeyFramePackerTest {
    @Test
    fun prependsCachedSpsPpsToKeyframesOnly() {
        val packer = AnnexBKeyFramePacker()
        assertFalse(packer.hasCodecConfig())

        val spsPps = byteArrayOf(0, 0, 0, 1, 0x67, 0x42, 0x00, 0x1E, 0, 0, 0, 1, 0x68, 0xCE.toByte())
        packer.onCodecConfig(spsPps)
        assertTrue(packer.hasCodecConfig())

        val idrSlice = byteArrayOf(0, 0, 0, 1, 0x65, 0x88.toByte(), 0x84.toByte())
        val packedIdr = packer.packFrame(idrSlice, isKeyframe = true)
        assertArrayEquals(spsPps + idrSlice, packedIdr)

        val pSlice = byteArrayOf(0, 0, 0, 1, 0x41, 0x9A.toByte())
        val packedP = packer.packFrame(pSlice, isKeyframe = false)
        assertArrayEquals(pSlice, packedP)

        // Does not double-prepend if SPS already present
        val alreadyWithSps = spsPps + idrSlice
        assertArrayEquals(alreadyWithSps, packer.packFrame(alreadyWithSps, isKeyframe = true))
    }
}

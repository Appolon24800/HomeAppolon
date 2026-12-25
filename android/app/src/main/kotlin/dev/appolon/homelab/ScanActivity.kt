package dev.appolon.homelab

import android.Manifest
import android.annotation.SuppressLint
import android.app.Activity
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.ImageFormat
import android.graphics.Matrix
import android.graphics.RectF
import android.graphics.SurfaceTexture
import android.hardware.camera2.CameraCaptureSession
import android.hardware.camera2.CameraCharacteristics
import android.hardware.camera2.CameraDevice
import android.hardware.camera2.CameraManager
import android.hardware.camera2.CaptureRequest
import android.media.ImageReader
import android.os.Bundle
import android.os.Handler
import android.os.HandlerThread
import android.util.Log
import android.util.Size
import android.view.Gravity
import android.view.Surface
import android.view.TextureView
import android.view.ViewGroup.LayoutParams.MATCH_PARENT
import android.view.ViewGroup.LayoutParams.WRAP_CONTENT
import android.widget.FrameLayout
import android.widget.TextView

/** Shows the camera until a QR code is in view. Rust reads the codes, without Google services. */
class ScanActivity : Activity(), TextureView.SurfaceTextureListener {
    private lateinit var preview: TextureView
    private lateinit var message: TextView
    private var worker: HandlerThread? = null
    private var camera: CameraDevice? = null
    private var reader: ImageReader? = null
    private var size = Size(1280, 720)
    private var sensor = 90
    private var done = false

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        preview = TextureView(this)
        message = TextView(this).apply {
            setText(R.string.scan_hint)
            setTextColor(getColor(android.R.color.white))
            setShadowLayer(6f, 0f, 0f, getColor(android.R.color.black))
            textSize = 16f
            gravity = Gravity.CENTER
            val edge = (24 * resources.displayMetrics.density).toInt()
            setPadding(edge, edge, edge, edge * 3)
        }
        setContentView(FrameLayout(this).apply {
            setBackgroundColor(getColor(android.R.color.black))
            addView(preview, FrameLayout.LayoutParams(MATCH_PARENT, MATCH_PARENT))
            addView(message, FrameLayout.LayoutParams(MATCH_PARENT, WRAP_CONTENT, Gravity.BOTTOM))
        })
        if (checkSelfPermission(Manifest.permission.CAMERA) != PackageManager.PERMISSION_GRANTED) {
            requestPermissions(arrayOf(Manifest.permission.CAMERA), 1)
        }
    }

    override fun onResume() {
        super.onResume()
        worker = HandlerThread("scan").apply { start() }
        if (preview.isAvailable) open() else preview.surfaceTextureListener = this
    }

    override fun onPause() {
        shut()
        super.onPause()
    }

    override fun onRequestPermissionsResult(code: Int, permissions: Array<String>, results: IntArray) {
        super.onRequestPermissionsResult(code, permissions, results)
        // An empty answer means the question itself was interrupted.
        if (results.isEmpty()) return
        if (results[0] == PackageManager.PERMISSION_GRANTED) open() else fail(R.string.scan_denied)
    }

    override fun onSurfaceTextureAvailable(texture: SurfaceTexture, width: Int, height: Int) = open()

    override fun onSurfaceTextureSizeChanged(texture: SurfaceTexture, width: Int, height: Int) = fit()

    override fun onSurfaceTextureDestroyed(texture: SurfaceTexture): Boolean = true

    override fun onSurfaceTextureUpdated(texture: SurfaceTexture) = Unit

    private fun fail(reason: Int) = runOnUiThread { message.setText(reason) }

    @SuppressLint("MissingPermission")
    private fun open() {
        if (camera != null || !preview.isAvailable) return
        if (checkSelfPermission(Manifest.permission.CAMERA) != PackageManager.PERMISSION_GRANTED) return
        val handler = Handler(worker?.looper ?: return)
        try {
            val manager = getSystemService(CameraManager::class.java)
            val facing = manager.cameraIdList.associateWith {
                manager.getCameraCharacteristics(it).get(CameraCharacteristics.LENS_FACING)
            }
            val id = facing.entries.firstOrNull { it.value == CameraCharacteristics.LENS_FACING_BACK }?.key
                ?: facing.keys.firstOrNull() ?: return fail(R.string.scan_failed)
            val about = manager.getCameraCharacteristics(id)
            sensor = about.get(CameraCharacteristics.SENSOR_ORIENTATION) ?: 90
            size = about.get(CameraCharacteristics.SCALER_STREAM_CONFIGURATION_MAP)
                ?.getOutputSizes(ImageFormat.YUV_420_888)
                ?.filter { it.width <= 1280 && it.height <= 960 }
                ?.maxByOrNull { it.width * it.height } ?: size
            preview.surfaceTexture?.setDefaultBufferSize(size.width, size.height)
            fit()
            manager.openCamera(id, object : CameraDevice.StateCallback() {
                override fun onOpened(device: CameraDevice) {
                    camera = device
                    // The Activity left while the camera was opening.
                    if (worker?.looper !== handler.looper) return shut()
                    capture(device, handler)
                }

                override fun onDisconnected(device: CameraDevice) {
                    device.close()
                    camera = null
                }

                override fun onError(device: CameraDevice, error: Int) {
                    device.close()
                    camera = null
                    fail(R.string.scan_failed)
                }
            }, handler)
        } catch (error: Exception) {
            Log.w(Native.TAG, "cannot open the camera: ${error.javaClass.simpleName}")
            fail(R.string.scan_failed)
        }
    }

    @Suppress("DEPRECATION")
    private fun capture(device: CameraDevice, handler: Handler) {
        try {
            val texture = preview.surfaceTexture ?: return
            val shown = Surface(texture)
            val frames = ImageReader.newInstance(size.width, size.height, ImageFormat.YUV_420_888, 2)
            reader = frames
            frames.setOnImageAvailableListener({ read(it) }, handler)
            device.createCaptureSession(
                listOf(shown, frames.surface),
                object : CameraCaptureSession.StateCallback() {
                    override fun onConfigured(session: CameraCaptureSession) {
                        try {
                            val request = device.createCaptureRequest(CameraDevice.TEMPLATE_PREVIEW).apply {
                                addTarget(shown)
                                addTarget(frames.surface)
                                set(
                                    CaptureRequest.CONTROL_AF_MODE,
                                    CaptureRequest.CONTROL_AF_MODE_CONTINUOUS_PICTURE,
                                )
                            }
                            session.setRepeatingRequest(request.build(), null, handler)
                        } catch (_: Exception) {
                            // The camera closed while it was being set up.
                        }
                    }

                    override fun onConfigureFailed(session: CameraCaptureSession) = fail(R.string.scan_failed)
                },
                handler,
            )
        } catch (error: Exception) {
            Log.w(Native.TAG, "cannot start the camera: ${error.javaClass.simpleName}")
            fail(R.string.scan_failed)
        }
    }

    /** The first plane is the brightness, which is all a QR code has. */
    private fun read(frames: ImageReader) {
        val image = try {
            frames.acquireLatestImage()
        } catch (_: IllegalStateException) {
            null
        } ?: return
        val text = image.use {
            val plane = it.planes[0]
            val luma = ByteArray(plane.buffer.remaining())
            plane.buffer.get(luma)
            if (done || !Native.started) null else Native.readQr(luma, it.width, it.height, plane.rowStride)
        }
        if (text.isNullOrEmpty()) return
        runOnUiThread {
            if (done) return@runOnUiThread
            done = true
            setResult(RESULT_OK, Intent().putExtra(TEXT, text))
            finish()
        }
    }

    /** Fills the view with the picture and cuts what is over, however the phone is held. */
    private fun fit() {
        val width = preview.width.toFloat()
        val height = preview.height.toFloat()
        if (width == 0f || height == 0f) return
        @Suppress("DEPRECATION")
        val rotation = windowManager.defaultDisplay.rotation * 90
        val upright = (sensor - rotation + 360) % 180 != 0
        val wide = (if (upright) size.height else size.width).toFloat()
        val high = (if (upright) size.width else size.height).toFloat()
        val scale = maxOf(width / wide, height / high)
        val matrix = Matrix()
        val view = RectF(0f, 0f, width, height)
        if (rotation % 180 != 0) {
            // The texture is turned for an upright phone.
            val turned = RectF(0f, 0f, height, width)
            turned.offset(view.centerX() - turned.centerX(), view.centerY() - turned.centerY())
            matrix.setRectToRect(view, turned, Matrix.ScaleToFit.FILL)
            matrix.postScale(high * scale / height, wide * scale / width, view.centerX(), view.centerY())
            matrix.postRotate(if (rotation == 90) 270f else 90f, view.centerX(), view.centerY())
        } else {
            matrix.setScale(wide * scale / width, high * scale / height, view.centerX(), view.centerY())
            if (rotation == 180) matrix.postRotate(180f, view.centerX(), view.centerY())
        }
        preview.setTransform(matrix)
    }

    private fun shut() {
        camera?.close()
        camera = null
        reader?.close()
        reader = null
        worker?.quitSafely()
        worker = null
    }

    companion object {
        const val TEXT = "text"
    }
}

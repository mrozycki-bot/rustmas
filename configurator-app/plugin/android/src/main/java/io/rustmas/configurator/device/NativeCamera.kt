package io.rustmas.configurator.device

import android.annotation.SuppressLint
import android.app.Activity
import android.content.Context
import android.graphics.BitmapFactory
import android.graphics.ImageFormat
import android.graphics.Matrix
import android.graphics.RectF
import android.graphics.SurfaceTexture
import android.graphics.YuvImage
import android.hardware.camera2.CameraCaptureSession
import android.hardware.camera2.CameraCharacteristics
import android.hardware.camera2.CameraDevice
import android.hardware.camera2.CameraManager
import android.hardware.camera2.CameraMetadata
import android.hardware.camera2.CaptureRequest
import android.hardware.camera2.CaptureResult
import android.hardware.camera2.TotalCaptureResult
import android.media.Image
import android.media.ImageReader
import android.os.Handler
import android.os.HandlerThread
import android.os.SystemClock
import android.util.Base64
import android.util.Size
import android.view.Gravity
import android.view.Surface
import android.view.TextureView
import android.view.View
import android.view.ViewGroup
import android.webkit.WebView
import android.widget.FrameLayout
import java.io.ByteArrayOutputStream
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import kotlin.math.abs
import kotlin.math.max

/** What `cameraOpen` tells. */
class CameraOpened(
    val width: Int,
    val height: Int,
    val locked: List<String>,
    val automatic: List<String>,
    val name: String,
)

/** A picture: JPEG bytes as base64, and its size. */
class CameraShot(val data: String, val width: Int, val height: Int)

/**
 * The back camera through Camera2, with a preview behind the web view, exposure, white balance and
 * focus locked as far as the camera allows, and frames which can be asked for by time: the first
 * frame whose exposure began after the request.
 *
 * Blocking calls (open, take) must not run on the main thread.
 */
class NativeCamera(private val activity: Activity, private val webView: () -> WebView?) {
    private val manager = activity.getSystemService(Context.CAMERA_SERVICE) as CameraManager
    private var thread: HandlerThread? = null
    private var handler: Handler? = null
    private var device: CameraDevice? = null
    private var session: CameraCaptureSession? = null
    private var reader: ImageReader? = null
    private var texture: TextureView? = null
    private var characteristics: CameraCharacteristics? = null
    private var size = Size(0, 0)

    private val lock = Object()

    /** The request which waits for a frame, and since when. */
    private var waiting: Waiting? = null

    private class Waiting(val sinceNanos: Long, val latch: CountDownLatch = CountDownLatch(1)) {
        var picture: CameraShot? = null
        var error: String? = null
        var skipped = 0
    }

    /** The last result of the preview, for reading the settings which auto exposure has found. */
    @Volatile private var lastResult: TotalCaptureResult? = null

    private fun msg(en: String, pl: String): String = if (isPolish(activity)) pl else en

    /** Opens the camera, shows the preview, and waits for the settings to settle, then locks them. */
    @SuppressLint("MissingPermission")
    fun open(): CameraOpened {
        close()
        val thread = HandlerThread("native-camera").also { it.start() }
        this.thread = thread
        val handler = Handler(thread.looper)
        this.handler = handler

        val id = manager.cameraIdList.firstOrNull {
            manager.getCameraCharacteristics(it).get(CameraCharacteristics.LENS_FACING) ==
                CameraCharacteristics.LENS_FACING_BACK
        } ?: manager.cameraIdList.firstOrNull() ?: throw Exception(
            msg("this device has no camera", "to urządzenie nie ma aparatu"),
        )
        val chars = manager.getCameraCharacteristics(id)
        characteristics = chars

        val map = chars.get(CameraCharacteristics.SCALER_STREAM_CONFIGURATION_MAP)
            ?: throw Exception(
                msg(
                    "the camera has no stream configurations",
                    "aparat nie udostępnia konfiguracji strumienia",
                ),
            )
        size = chooseSize(map.getOutputSizes(ImageFormat.YUV_420_888)?.toList().orEmpty())
        val previewSizes = map.getOutputSizes(SurfaceTexture::class.java)?.toList().orEmpty()
        if (previewSizes.none { it == size }) {
            // Both streams must have the same size to share one request cheaply; if the preview
            // cannot, use what it can.
            size = chooseSize(previewSizes)
        }

        val reader = ImageReader.newInstance(size.width, size.height, ImageFormat.YUV_420_888, 3)
        this.reader = reader
        reader.setOnImageAvailableListener({ r -> onFrame(r) }, handler)

        val surface = showPreview(handler)

        // The device.
        val opened = CountDownLatch(1)
        var openError: String? = null
        manager.openCamera(id, object : CameraDevice.StateCallback() {
            override fun onOpened(camera: CameraDevice) {
                device = camera
                opened.countDown()
            }

            override fun onDisconnected(camera: CameraDevice) {
                camera.close()
                openError = msg("the camera was disconnected", "aparat został rozłączony")
                opened.countDown()
            }

            override fun onError(camera: CameraDevice, error: Int) {
                camera.close()
                openError = msg(
                    "the camera failed (error $error)",
                    "błąd aparatu (kod $error)",
                )
                opened.countDown()
            }
        }, handler)
        if (!opened.await(10, TimeUnit.SECONDS)) {
            throw Exception(msg("the camera did not open", "nie udało się otworzyć aparatu"))
        }
        openError?.let { throw Exception(it) }
        val camera = device ?: throw Exception(
            msg("the camera did not open", "nie udało się otworzyć aparatu"),
        )

        // The session.
        val configured = CountDownLatch(1)
        var sessionError: String? = null
        @Suppress("DEPRECATION")
        camera.createCaptureSession(
            listOf(surface, reader.surface),
            object : CameraCaptureSession.StateCallback() {
                override fun onConfigured(s: CameraCaptureSession) {
                    session = s
                    configured.countDown()
                }

                override fun onConfigureFailed(s: CameraCaptureSession) {
                    sessionError = msg(
                        "the camera could not be configured",
                        "nie udało się skonfigurować aparatu",
                    )
                    configured.countDown()
                }
            },
            handler,
        )
        if (!configured.await(10, TimeUnit.SECONDS)) {
            throw Exception(msg("the camera was not configured", "aparat nie został skonfigurowany"))
        }
        sessionError?.let { throw Exception(it) }
        val s = session ?: throw Exception(
            msg("the camera was not configured", "aparat nie został skonfigurowany"),
        )

        val builder = camera.createCaptureRequest(CameraDevice.TEMPLATE_PREVIEW)
        builder.addTarget(surface)
        builder.addTarget(reader.surface)
        builder.set(CaptureRequest.CONTROL_MODE, CameraMetadata.CONTROL_MODE_AUTO)
        builder.set(
            CaptureRequest.CONTROL_AF_MODE,
            CameraMetadata.CONTROL_AF_MODE_CONTINUOUS_VIDEO,
        )
        val callback = object : CameraCaptureSession.CaptureCallback() {
            override fun onCaptureCompleted(
                session: CameraCaptureSession,
                request: CaptureRequest,
                result: TotalCaptureResult,
            ) {
                lastResult = result
            }
        }
        s.setRepeatingRequest(builder.build(), callback, handler)

        // Lets auto exposure, white balance and focus find their values, then holds them.
        Thread.sleep(SETTLE_MS)
        val (locked, automatic) = lockSettings(s, camera, chars, builder, callback, handler)
        return CameraOpened(
            width = if (swapsSides()) size.height else size.width,
            height = if (swapsSides()) size.width else size.height,
            locked = locked,
            automatic = automatic,
            name = if (chars.get(CameraCharacteristics.LENS_FACING) ==
                CameraCharacteristics.LENS_FACING_BACK) "back" else "front",
        )
    }

    /** The largest size with a long side of at most 1920 pixels, preferring 16:9 and 4:3. */
    private fun chooseSize(sizes: List<Size>): Size {
        val fits = sizes.filter { max(it.width, it.height) <= MAX_SIDE }
        val pool = if (fits.isEmpty()) sizes else fits
        if (pool.isEmpty()) {
            throw Exception(msg("the camera has no usable size", "aparat nie ma obsługiwanej rozdzielczości"))
        }
        return pool.maxByOrNull { it.width.toLong() * it.height } ?: pool.first()
    }

    private fun swapsSides(): Boolean {
        val rotation = rotationDegrees()
        return rotation == 90 || rotation == 270
    }

    /** How many degrees a frame has to be turned clockwise to be upright on the display. */
    private fun rotationDegrees(): Int {
        val sensor = characteristics?.get(CameraCharacteristics.SENSOR_ORIENTATION) ?: 90
        val display = when (displayRotation()) {
            Surface.ROTATION_90 -> 90
            Surface.ROTATION_180 -> 180
            Surface.ROTATION_270 -> 270
            else -> 0
        }
        return (sensor - display + 360) % 360
    }

    @Suppress("DEPRECATION")
    private fun displayRotation(): Int = activity.windowManager.defaultDisplay.rotation

    private fun lockSettings(
        session: CameraCaptureSession,
        camera: CameraDevice,
        chars: CameraCharacteristics,
        preview: android.hardware.camera2.CaptureRequest.Builder,
        callback: CameraCaptureSession.CaptureCallback,
        handler: Handler,
    ): Pair<List<String>, List<String>> {
        val locked = mutableListOf<String>()
        val automatic = mutableListOf<String>()
        val result = lastResult
        val capabilities = chars.get(CameraCharacteristics.REQUEST_AVAILABLE_CAPABILITIES)
            ?.toList().orEmpty()
        val manualSensor = capabilities.contains(
            CameraMetadata.REQUEST_AVAILABLE_CAPABILITIES_MANUAL_SENSOR,
        )

        // Exposure: the time and sensitivity auto exposure has found, or at least its lock.
        var lockedExposure = false
        var aeLockAsked = false
        val time = result?.get(CaptureResult.SENSOR_EXPOSURE_TIME)
        val iso = result?.get(CaptureResult.SENSOR_SENSITIVITY)
        if (manualSensor && time != null && iso != null) {
            preview.set(CaptureRequest.CONTROL_AE_MODE, CameraMetadata.CONTROL_AE_MODE_OFF)
            preview.set(CaptureRequest.SENSOR_EXPOSURE_TIME, time)
            preview.set(CaptureRequest.SENSOR_SENSITIVITY, iso)
            result.get(CaptureResult.SENSOR_FRAME_DURATION)?.let {
                preview.set(CaptureRequest.SENSOR_FRAME_DURATION, it)
            }
            lockedExposure = true
        } else {
            // Asked for, and believed only if the results say so.
            preview.set(CaptureRequest.CONTROL_AE_LOCK, true)
            aeLockAsked = true
        }

        // White balance.
        preview.set(CaptureRequest.CONTROL_AWB_LOCK, true)

        // Focus: a camera without a focus motor has nothing to lock; otherwise, where it is now.
        val minimum = chars.get(CameraCharacteristics.LENS_INFO_MINIMUM_FOCUS_DISTANCE) ?: 0f
        val distance = result?.get(CaptureResult.LENS_FOCUS_DISTANCE)
        if (minimum == 0f) {
            locked.add("focus")
        } else if (distance != null && manualSensor) {
            preview.set(CaptureRequest.CONTROL_AF_MODE, CameraMetadata.CONTROL_AF_MODE_OFF)
            preview.set(CaptureRequest.LENS_FOCUS_DISTANCE, distance)
            locked.add("focus")
        } else {
            automatic.add("focus")
        }

        session.setRepeatingRequest(preview.build(), callback, handler)

        // What the camera reports it is doing now, after a few frames with the new request.
        lastResult = null
        val deadline = SystemClock.elapsedRealtime() + 2000
        while (lastResult == null && SystemClock.elapsedRealtime() < deadline) Thread.sleep(50)
        Thread.sleep(300)
        val now = lastResult
        val exposureLocked = lockedExposure ||
            (aeLockAsked && now?.get(CaptureResult.CONTROL_AE_LOCK) == true)
        val whiteBalanceLocked = now?.get(CaptureResult.CONTROL_AWB_LOCK) == true
        if (exposureLocked) locked.add("exposure") else automatic.add("exposure")
        if (whiteBalanceLocked) locked.add("white balance") else automatic.add("white balance")
        // In the order of the list: exposure, white balance, focus.
        val ordered = listOf("exposure", "white balance", "focus")
        return Pair(
            ordered.filter { locked.contains(it) },
            ordered.filter { automatic.contains(it) },
        )
    }

    /** Puts a texture view behind the web view and makes the web view see through. */
    private fun showPreview(handler: Handler): Surface {
        val ready = CountDownLatch(1)
        var surface: Surface? = null
        activity.runOnUiThread {
            val web = webView()
            val parent = web?.parent as? ViewGroup
            val view = TextureView(activity)
            view.surfaceTextureListener = object : TextureView.SurfaceTextureListener {
                override fun onSurfaceTextureAvailable(t: SurfaceTexture, w: Int, h: Int) {
                    t.setDefaultBufferSize(size.width, size.height)
                    surface = Surface(t)
                    configureTransform(view, w, h)
                    ready.countDown()
                }

                override fun onSurfaceTextureSizeChanged(t: SurfaceTexture, w: Int, h: Int) {
                    configureTransform(view, w, h)
                }

                override fun onSurfaceTextureDestroyed(t: SurfaceTexture): Boolean = true
                override fun onSurfaceTextureUpdated(t: SurfaceTexture) {}
            }
            texture = view
            if (parent != null) {
                parent.addView(
                    view,
                    0,
                    FrameLayout.LayoutParams(
                        ViewGroup.LayoutParams.MATCH_PARENT,
                        ViewGroup.LayoutParams.MATCH_PARENT,
                        Gravity.CENTER,
                    ),
                )
                web.setBackgroundColor(0)
            } else {
                activity.addContentView(
                    view,
                    ViewGroup.LayoutParams(
                        ViewGroup.LayoutParams.MATCH_PARENT,
                        ViewGroup.LayoutParams.MATCH_PARENT,
                    ),
                )
            }
        }
        if (!ready.await(5, TimeUnit.SECONDS)) {
            throw Exception(msg("the preview could not be shown", "nie udało się wyświetlić podglądu"))
        }
        return surface ?: throw Exception(
            msg("the preview could not be shown", "nie udało się wyświetlić podglądu"),
        )
    }

    /** Fills the view with the preview, turned the right way and cropped, not stretched. */
    private fun configureTransform(view: TextureView, viewWidth: Int, viewHeight: Int) {
        if (viewWidth == 0 || viewHeight == 0) return
        val matrix = Matrix()
        val viewRect = RectF(0f, 0f, viewWidth.toFloat(), viewHeight.toFloat())
        val centerX = viewRect.centerX()
        val centerY = viewRect.centerY()
        val rotation = displayRotation()
        // The buffer is in the orientation of the sensor, landscape.
        val bufferRect = RectF(0f, 0f, size.height.toFloat(), size.width.toFloat())
        when (rotation) {
            Surface.ROTATION_90, Surface.ROTATION_270 -> {
                val landscape = RectF(0f, 0f, size.width.toFloat(), size.height.toFloat())
                landscape.offset(centerX - landscape.centerX(), centerY - landscape.centerY())
                matrix.setRectToRect(viewRect, landscape, Matrix.ScaleToFit.FILL)
                val scale = max(
                    viewHeight.toFloat() / size.height,
                    viewWidth.toFloat() / size.width,
                )
                matrix.postScale(scale, scale, centerX, centerY)
                matrix.postRotate(90f * (rotation - 2), centerX, centerY)
            }
            Surface.ROTATION_180 -> matrix.postRotate(180f, centerX, centerY)
            else -> {
                // Portrait: the texture is stretched over the view; undo that, then crop.
                bufferRect.offset(centerX - bufferRect.centerX(), centerY - bufferRect.centerY())
                val scaleToBuffer = max(
                    viewWidth.toFloat() / size.height,
                    viewHeight.toFloat() / size.width,
                )
                matrix.setScale(
                    size.height * scaleToBuffer / viewWidth,
                    size.width * scaleToBuffer / viewHeight,
                    centerX,
                    centerY,
                )
            }
        }
        view.setTransform(matrix)
    }

    /** A new frame of the stream. */
    private fun onFrame(reader: ImageReader) {
        val image = try {
            reader.acquireLatestImage()
        } catch (e: Exception) {
            null
        } ?: return
        try {
            val wait = synchronized(lock) { waiting } ?: return
            if (wait.picture != null || wait.error != null) return
            val chars = characteristics
            val realtime = chars?.get(CameraCharacteristics.SENSOR_INFO_TIMESTAMP_SOURCE) ==
                CameraMetadata.SENSOR_INFO_TIMESTAMP_SOURCE_REALTIME
            val fresh = if (realtime) {
                image.timestamp > wait.sinceNanos
            } else {
                // The clock of the sensor is not ours: let the frames which were being exposed
                // when the request came go by.
                wait.skipped++ >= SKIPPED_FRAMES
            }
            if (!fresh) return
            try {
                wait.picture = encode(image)
            } catch (e: Exception) {
                wait.error = msg(
                    "the picture could not be encoded: ${e.message}",
                    "nie udało się zakodować zdjęcia: ${e.message}",
                )
            }
            wait.latch.countDown()
        } finally {
            image.close()
        }
    }

    /** The first frame whose exposure began after this call, as a JPEG turned upright. */
    fun take(): CameraShot {
        if (session == null) throw Exception(msg("the camera is not open", "aparat nie jest otwarty"))
        val wait = Waiting(SystemClock.elapsedRealtimeNanos())
        synchronized(lock) { waiting = wait }
        try {
            if (!wait.latch.await(FRAME_TIMEOUT_SECONDS, TimeUnit.SECONDS)) {
                throw Exception(
                    msg(
                        "the next frame took more than $FRAME_TIMEOUT_SECONDS seconds",
                        "oczekiwanie na kolejną klatkę przekroczyło $FRAME_TIMEOUT_SECONDS s",
                    ),
                )
            }
        } finally {
            synchronized(lock) { waiting = null }
        }
        wait.error?.let { throw Exception(it) }
        return wait.picture ?: throw Exception(msg("no picture", "brak zdjęcia"))
    }

    private fun encode(image: Image): CameraShot {
        val nv21 = nv21(image)
        val yuv = YuvImage(nv21, ImageFormat.NV21, image.width, image.height, null)
        val raw = ByteArrayOutputStream()
        yuv.compressToJpeg(android.graphics.Rect(0, 0, image.width, image.height), 100, raw)
        val bitmap = BitmapFactory.decodeByteArray(raw.toByteArray(), 0, raw.size())
        val degrees = rotationDegrees()
        val upright = if (degrees == 0) {
            bitmap
        } else {
            val matrix = Matrix()
            matrix.postRotate(degrees.toFloat())
            android.graphics.Bitmap.createBitmap(
                bitmap, 0, 0, bitmap.width, bitmap.height, matrix, true,
            )
        }
        val out = ByteArrayOutputStream()
        upright.compress(android.graphics.Bitmap.CompressFormat.JPEG, JPEG_QUALITY, out)
        val shot = CameraShot(
            Base64.encodeToString(out.toByteArray(), Base64.NO_WRAP),
            upright.width,
            upright.height,
        )
        if (upright !== bitmap) upright.recycle()
        bitmap.recycle()
        return shot
    }

    /** NV21 of a YUV_420_888 image, whatever its strides. */
    private fun nv21(image: Image): ByteArray {
        val width = image.width
        val height = image.height
        val out = ByteArray(width * height * 3 / 2)
        val y = image.planes[0]
        var position = 0
        for (row in 0 until height) {
            for (column in 0 until width) {
                out[position++] = y.buffer.get(row * y.rowStride + column * y.pixelStride)
            }
        }
        val u = image.planes[1]
        val v = image.planes[2]
        for (row in 0 until height / 2) {
            for (column in 0 until width / 2) {
                out[position++] = v.buffer.get(row * v.rowStride + column * v.pixelStride)
                out[position++] = u.buffer.get(row * u.rowStride + column * u.pixelStride)
            }
        }
        return out
    }

    fun close() {
        synchronized(lock) {
            waiting?.let {
                it.error = msg("the camera was closed", "aparat został zamknięty")
                it.latch.countDown()
            }
        }
        try {
            session?.close()
        } catch (_: Exception) {
        }
        session = null
        try {
            device?.close()
        } catch (_: Exception) {
        }
        device = null
        reader?.close()
        reader = null
        val view = texture
        texture = null
        if (view != null) {
            activity.runOnUiThread { (view.parent as? ViewGroup)?.removeView(view) }
        }
        thread?.quitSafely()
        thread = null
        handler = null
        lastResult = null
    }

    companion object {
        /** The longest side of a picture which is uploaded. */
        const val MAX_SIDE = 1920
        const val JPEG_QUALITY = 92

        /** How long auto exposure, white balance and focus get to find their values. */
        const val SETTLE_MS = 1500L
        const val FRAME_TIMEOUT_SECONDS = 5L

        /** Frames to let go by when the sensor's clock cannot be compared with ours. */
        const val SKIPPED_FRAMES = 3
    }
}

package work.mohitpatel.rustlink.ui

import android.annotation.SuppressLint
import android.content.Context
import android.net.Uri
import android.util.Size
import android.view.MotionEvent
import androidx.camera.core.Camera
import androidx.camera.core.CameraSelector
import androidx.camera.core.FocusMeteringAction
import androidx.camera.core.ImageAnalysis
import androidx.camera.core.ImageProxy
import androidx.camera.core.Preview
import androidx.camera.core.resolutionselector.ResolutionSelector
import androidx.camera.core.resolutionselector.ResolutionStrategy
import androidx.camera.lifecycle.ProcessCameraProvider
import androidx.camera.view.PreviewView
import androidx.core.content.ContextCompat
import androidx.lifecycle.LifecycleOwner
import com.google.mlkit.vision.barcode.BarcodeScanner
import com.google.mlkit.vision.barcode.BarcodeScannerOptions
import com.google.mlkit.vision.barcode.BarcodeScanning
import com.google.mlkit.vision.barcode.common.Barcode
import com.google.mlkit.vision.common.InputImage
import java.util.concurrent.ExecutorService
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean

/**
 * Reliable QR code scanner powered by CameraX + bundled Google ML Kit Barcode Scanning (100% offline).
 *
 * Replaces the previous raw Camera2 + 360x360 TextureView + ZXing pipeline which lacked continuous
 * autofocus, stretched the aspect ratio, downscaled dense hybrid QR codes below readable resolution,
 * and silently swallowed camera errors.
 */
class QrScannerController(
    private val context: Context,
    private val lifecycleOwner: LifecycleOwner,
    private val previewView: PreviewView,
    private val onDecoded: (String) -> Unit,
    private val onError: (String) -> Unit,
) {
    private var cameraProvider: ProcessCameraProvider? = null
    private var camera: Camera? = null
    private var analysisExecutor: ExecutorService? = null
    private var scanner: BarcodeScanner? = null
    private val delivered = AtomicBoolean(false)
    @Volatile
    private var running = false

    val isRunning: Boolean
        get() = running

    @SuppressLint("ClickableViewAccessibility")
    fun start() {
        delivered.set(false)
        running = true

        if (analysisExecutor == null || analysisExecutor?.isShutdown == true) {
            analysisExecutor = Executors.newSingleThreadExecutor { r ->
                Thread(r, "mlkit-qr-analyzer").apply { isDaemon = true }
            }
        }
        if (scanner == null) {
            scanner = createQrScanner()
        }

        // Tap-to-focus inside viewfinder for close-range PC monitors
        previewView.setOnTouchListener { _, event ->
            if (event.action == MotionEvent.ACTION_UP) {
                val cam = camera ?: return@setOnTouchListener false
                val point = previewView.meteringPointFactory.createPoint(event.x, event.y)
                val action = FocusMeteringAction.Builder(point, FocusMeteringAction.FLAG_AF or FocusMeteringAction.FLAG_AE)
                    .setAutoCancelDuration(3, TimeUnit.SECONDS)
                    .build()
                runCatching { cam.cameraControl.startFocusAndMetering(action) }
            }
            true
        }

        val providerFuture = ProcessCameraProvider.getInstance(context)
        providerFuture.addListener({
            if (!running) return@addListener
            try {
                val provider = providerFuture.get()
                cameraProvider = provider

                val previewRes = ResolutionSelector.Builder()
                    .setResolutionStrategy(
                        ResolutionStrategy(
                            Size(1280, 720),
                            ResolutionStrategy.FALLBACK_RULE_CLOSEST_HIGHER_THEN_LOWER
                        )
                    )
                    .build()

                val preview = Preview.Builder()
                    .setResolutionSelector(previewRes)
                    .build()
                    .also { it.surfaceProvider = previewView.surfaceProvider }

                val analysisRes = ResolutionSelector.Builder()
                    .setResolutionStrategy(
                        ResolutionStrategy(
                            Size(1280, 720),
                            ResolutionStrategy.FALLBACK_RULE_CLOSEST_HIGHER_THEN_LOWER
                        )
                    )
                    .build()

                val analysis = ImageAnalysis.Builder()
                    .setResolutionSelector(analysisRes)
                    .setBackpressureStrategy(ImageAnalysis.STRATEGY_KEEP_ONLY_LATEST)
                    .build()

                val exec = analysisExecutor ?: return@addListener
                analysis.setAnalyzer(exec) { imageProxy ->
                    analyzeFrame(imageProxy)
                }

                val selector = if (provider.hasCamera(CameraSelector.DEFAULT_BACK_CAMERA)) {
                    CameraSelector.DEFAULT_BACK_CAMERA
                } else {
                    CameraSelector.DEFAULT_FRONT_CAMERA
                }

                provider.unbindAll()
                camera = provider.bindToLifecycle(lifecycleOwner, selector, preview, analysis)

                // Trigger initial center autofocus lock once preview attaches
                previewView.post {
                    val cam = camera ?: return@post
                    val cx = previewView.width / 2f
                    val cy = previewView.height / 2f
                    if (cx > 0f && cy > 0f) {
                        val pt = previewView.meteringPointFactory.createPoint(cx, cy)
                        val af = FocusMeteringAction.Builder(pt, FocusMeteringAction.FLAG_AF or FocusMeteringAction.FLAG_AE)
                            .setAutoCancelDuration(4, TimeUnit.SECONDS)
                            .build()
                        runCatching { cam.cameraControl.startFocusAndMetering(af) }
                    }
                }
            } catch (t: Throwable) {
                running = false
                val msg = t.message?.takeIf { it.isNotBlank() } ?: t.javaClass.simpleName
                onError("Camera failed to start: $msg")
            }
        }, ContextCompat.getMainExecutor(context))
    }

    @androidx.annotation.OptIn(androidx.camera.core.ExperimentalGetImage::class)
    private fun analyzeFrame(imageProxy: ImageProxy) {
        if (!running || delivered.get()) {
            imageProxy.close()
            return
        }
        val mediaImage = imageProxy.image
        if (mediaImage == null) {
            imageProxy.close()
            return
        }
        val client = scanner
        if (client == null) {
            imageProxy.close()
            return
        }
        val input = InputImage.fromMediaImage(mediaImage, imageProxy.imageInfo.rotationDegrees)
        client.process(input)
            .addOnSuccessListener { barcodes ->
                val raw = barcodes.firstNotNullOfOrNull { bc ->
                    bc.rawValue?.takeIf { it.isNotBlank() }
                }
                if (raw != null && delivered.compareAndSet(false, true)) {
                    previewView.post { onDecoded(raw) }
                }
            }
            .addOnFailureListener { e ->
                if (!delivered.get() && running) {
                    val msg = e.message.orEmpty()
                    if (msg.contains("model", ignoreCase = true) || msg.contains("unavailable", ignoreCase = true)) {
                        running = false
                        previewView.post { onError("ML Kit scanner error: $msg") }
                    }
                }
            }
            .addOnCompleteListener {
                imageProxy.close()
            }
    }

    fun stop() {
        running = false
        camera = null
        runCatching { cameraProvider?.unbindAll() }
        previewView.setOnTouchListener(null)
    }

    fun release() {
        stop()
        runCatching { scanner?.close() }
        scanner = null
        runCatching { analysisExecutor?.shutdownNow() }
        analysisExecutor = null
    }

    companion object {
        private fun createQrScanner(): BarcodeScanner {
            val opts = BarcodeScannerOptions.Builder()
                .setBarcodeFormats(Barcode.FORMAT_QR_CODE)
                .build()
            return BarcodeScanning.getClient(opts)
        }

        fun decodeQrFromUri(
            context: Context,
            uri: Uri,
            onResult: (decoded: String?, error: String?) -> Unit,
        ) {
            val client = createQrScanner()
            try {
                val input = InputImage.fromFilePath(context, uri)
                client.process(input)
                    .addOnSuccessListener { barcodes ->
                        val raw = barcodes.firstNotNullOfOrNull { bc ->
                            bc.rawValue?.takeIf { it.isNotBlank() }
                        }
                        onResult(raw, null)
                    }
                    .addOnFailureListener { e ->
                        onResult(null, e.message ?: "Failed to scan image")
                    }
                    .addOnCompleteListener {
                        runCatching { client.close() }
                    }
            } catch (t: Throwable) {
                runCatching { client.close() }
                onResult(null, t.message ?: "Cannot open selected image")
            }
        }
    }
}

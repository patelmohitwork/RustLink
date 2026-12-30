package work.mohitpatel.rustlink.ui

import android.Manifest
import android.content.pm.PackageManager
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Canvas
import android.graphics.ColorMatrix
import android.graphics.ColorMatrixColorFilter
import android.graphics.Matrix
import android.graphics.Paint
import android.graphics.pdf.PdfDocument
import android.os.Bundle
import android.util.Size
import android.view.View
import android.widget.Toast
import androidx.activity.result.contract.ActivityResultContracts
import androidx.appcompat.app.AppCompatActivity
import androidx.camera.core.CameraSelector
import androidx.camera.core.ImageAnalysis
import androidx.camera.core.ImageCapture
import androidx.camera.core.ImageCaptureException
import androidx.camera.core.ImageProxy
import androidx.camera.core.Preview
import androidx.camera.core.resolutionselector.ResolutionSelector
import androidx.camera.core.resolutionselector.ResolutionStrategy
import androidx.camera.lifecycle.ProcessCameraProvider
import androidx.core.content.ContextCompat
import com.google.mlkit.vision.barcode.BarcodeScanner
import com.google.mlkit.vision.barcode.BarcodeScannerOptions
import com.google.mlkit.vision.barcode.BarcodeScanning
import com.google.mlkit.vision.barcode.common.Barcode
import com.google.mlkit.vision.common.InputImage
import work.mohitpatel.rustlink.databinding.ActivityScannerBinding
import work.mohitpatel.rustlink.service.RustLinkSyncService
import work.mohitpatel.rustlink.util.AppUtils
import java.io.ByteArrayOutputStream
import java.io.File
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale
import java.util.concurrent.ExecutorService
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicBoolean

/**
 * #19 Phone-as-Scanner: reuses bundled CameraX 1.4.1 + offline ML Kit 17.3.0
 * for all-format barcode/QR scanning -> PC clipboard and document snap -> PNG/PDF -> PC.
 */
class ScannerActivity : AppCompatActivity() {

    private lateinit var b: ActivityScannerBinding
    private var cameraProvider: ProcessCameraProvider? = null
    private var imageCapture: ImageCapture? = null
    private var analysisExec: ExecutorService? = null
    private var barcodeScanner: BarcodeScanner? = null
    private var isDocMode = false
    private val barcodeLocked = AtomicBoolean(false)
    private var lastBarcodeValue = ""
    private var rawDocBitmap: Bitmap? = null

    private val camPermLauncher = registerForActivityResult(ActivityResultContracts.RequestPermission()) { ok ->
        if (ok) bindCamera() else {
            Toast.makeText(this, "Camera permission is required to scan", Toast.LENGTH_SHORT).show()
            finish()
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        b = ActivityScannerBinding.inflate(layoutInflater)
        setContentView(b.root)

        analysisExec = Executors.newSingleThreadExecutor { r ->
            Thread(r, "rl-scanner").apply { isDaemon = true }
        }
        val opts = BarcodeScannerOptions.Builder()
            .setBarcodeFormats(Barcode.FORMAT_ALL_FORMATS)
            .build()
        barcodeScanner = BarcodeScanning.getClient(opts)

        b.btnScanClose.setOnClickListener { finish() }
        b.btnModeBarcode.setOnClickListener { switchMode(doc = false) }
        b.btnModeDoc.setOnClickListener { switchMode(doc = true) }

        b.btnSendBarcode.setOnClickListener {
            if (lastBarcodeValue.isNotBlank()) {
                AppUtils.setClipboardText(this, lastBarcodeValue)
                val ok = RustLinkSyncService.pushClipboard(this, lastBarcodeValue, System.currentTimeMillis(), force = true)
                Toast.makeText(
                    this,
                    if (ok) "Sent scanned code to PC clipboard" else "Copied locally — queued for PC",
                    Toast.LENGTH_SHORT
                ).show()
                finish()
            }
        }
        b.btnScanAgain.setOnClickListener {
            barcodeLocked.set(false)
            lastBarcodeValue = ""
            b.rowBarcodeActions.visibility = View.GONE
            b.txtScanStatus.text = "Point camera at any QR code or barcode (works offline)."
        }

        b.btnCaptureDoc.setOnClickListener { captureDocument() }
        b.chkCrispDoc.setOnCheckedChangeListener { _, _ -> updateDocPreview() }
        b.btnRetakeDoc.setOnClickListener {
            rawDocBitmap?.recycle()
            rawDocBitmap = null
            b.imgDocPreview.visibility = View.GONE
            b.scanPreview.visibility = View.VISIBLE
            b.rowDocSend.visibility = View.GONE
            b.rowDocCapture.visibility = View.VISIBLE
            b.txtScanStatus.text = "Frame the document cleanly and tap Capture."
        }
        b.btnSendDocPng.setOnClickListener { sendScannedDoc(asPdf = false) }
        b.btnSendDocPdf.setOnClickListener { sendScannedDoc(asPdf = true) }

        if (ContextCompat.checkSelfPermission(this, Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED) {
            bindCamera()
        } else {
            camPermLauncher.launch(Manifest.permission.CAMERA)
        }
    }

    private fun switchMode(doc: Boolean) {
        isDocMode = doc
        barcodeLocked.set(false)
        b.imgDocPreview.visibility = View.GONE
        b.scanPreview.visibility = View.VISIBLE
        b.rowBarcodeActions.visibility = View.GONE
        b.rowDocSend.visibility = View.GONE
        b.rowDocCapture.visibility = if (doc) View.VISIBLE else View.GONE
        b.txtScanStatus.text = if (doc) {
            "Frame the document cleanly and tap Capture."
        } else {
            "Point camera at any QR code or barcode (works offline)."
        }
        bindCamera()
    }

    private fun bindCamera() {
        val future = ProcessCameraProvider.getInstance(this)
        future.addListener({
            val provider = runCatching { future.get() }.getOrNull() ?: return@addListener
            cameraProvider = provider
            provider.unbindAll()

            val res = ResolutionSelector.Builder()
                .setResolutionStrategy(
                    ResolutionStrategy(Size(1280, 720), ResolutionStrategy.FALLBACK_RULE_CLOSEST_HIGHER_THEN_LOWER)
                )
                .build()
            val preview = Preview.Builder()
                .setResolutionSelector(res)
                .build()
                .also { it.surfaceProvider = b.scanPreview.surfaceProvider }

            val selector = if (provider.hasCamera(CameraSelector.DEFAULT_BACK_CAMERA)) {
                CameraSelector.DEFAULT_BACK_CAMERA
            } else {
                CameraSelector.DEFAULT_FRONT_CAMERA
            }

            if (isDocMode) {
                val cap = ImageCapture.Builder()
                    .setCaptureMode(ImageCapture.CAPTURE_MODE_MAXIMIZE_QUALITY)
                    .build()
                imageCapture = cap
                provider.bindToLifecycle(this, selector, preview, cap)
            } else {
                val analysis = ImageAnalysis.Builder()
                    .setResolutionSelector(res)
                    .setBackpressureStrategy(ImageAnalysis.STRATEGY_KEEP_ONLY_LATEST)
                    .build()
                val exec = analysisExec ?: return@addListener
                analysis.setAnalyzer(exec) { proxy -> analyzeBarcode(proxy) }
                provider.bindToLifecycle(this, selector, preview, analysis)
            }
        }, ContextCompat.getMainExecutor(this))
    }

    @androidx.annotation.OptIn(androidx.camera.core.ExperimentalGetImage::class)
    private fun analyzeBarcode(proxy: ImageProxy) {
        if (isDocMode || barcodeLocked.get()) {
            proxy.close()
            return
        }
        val media = proxy.image
        val client = barcodeScanner
        if (media == null || client == null) {
            proxy.close()
            return
        }
        val input = InputImage.fromMediaImage(media, proxy.imageInfo.rotationDegrees)
        client.process(input)
            .addOnSuccessListener { list ->
                val value = list.firstNotNullOfOrNull { it.rawValue?.takeIf { s -> s.isNotBlank() } }
                if (value != null && barcodeLocked.compareAndSet(false, true)) {
                    lastBarcodeValue = value
                    runOnUiThread {
                        b.txtScanStatus.text = "Scanned: $value"
                        b.rowBarcodeActions.visibility = View.VISIBLE
                    }
                }
            }
            .addOnCompleteListener { proxy.close() }
    }

    private fun captureDocument() {
        val cap = imageCapture ?: return
        val outFile = File(cacheDir, "rl_scan_tmp.jpg")
        val opts = ImageCapture.OutputFileOptions.Builder(outFile).build()
        b.txtScanStatus.text = "Capturing…"
        cap.takePicture(opts, ContextCompat.getMainExecutor(this), object : ImageCapture.OnImageSavedCallback {
            override fun onImageSaved(outputFileResults: ImageCapture.OutputFileResults) {
                val bmp = BitmapFactory.decodeFile(outFile.absolutePath)
                if (bmp == null) {
                    b.txtScanStatus.text = "Failed to decode captured image."
                    return
                }
                val maxSide = maxOf(bmp.width, bmp.height)
                rawDocBitmap = if (maxSide > 1800) {
                    val ratio = 1800f / maxSide
                    val scaled = Bitmap.createScaledBitmap(
                        bmp,
                        (bmp.width * ratio).toInt().coerceAtLeast(1),
                        (bmp.height * ratio).toInt().coerceAtLeast(1),
                        true
                    )
                    bmp.recycle()
                    scaled
                } else {
                    bmp
                }
                b.scanPreview.visibility = View.GONE
                b.imgDocPreview.visibility = View.VISIBLE
                b.rowDocCapture.visibility = View.GONE
                b.rowDocSend.visibility = View.VISIBLE
                b.txtScanStatus.text = "Review scan and send to PC."
                updateDocPreview()
            }

            override fun onError(exception: ImageCaptureException) {
                b.txtScanStatus.text = "Capture failed: ${exception.message}"
            }
        })
    }

    private fun buildDisplayBitmap(): Bitmap? {
        val src = rawDocBitmap ?: return null
        if (!b.chkCrispDoc.isChecked) return src
        val out = Bitmap.createBitmap(src.width, src.height, Bitmap.Config.ARGB_8888)
        val canvas = Canvas(out)
        val sat = ColorMatrix().apply { setSaturation(0f) }
        val contrast = 1.45f
        val shift = (-0.5f * contrast + 0.5f) * 255f + 22f
        val con = ColorMatrix(
            floatArrayOf(
                contrast, 0f, 0f, 0f, shift,
                0f, contrast, 0f, 0f, shift,
                0f, 0f, contrast, 0f, shift,
                0f, 0f, 0f, 1f, 0f
            )
        )
        sat.postConcat(con)
        val paint = Paint().apply { colorFilter = ColorMatrixColorFilter(sat) }
        canvas.drawBitmap(src, Matrix(), paint)
        return out
    }

    private fun updateDocPreview() {
        val bmp = buildDisplayBitmap() ?: return
        b.imgDocPreview.setImageBitmap(bmp)
    }

    private fun sendScannedDoc(asPdf: Boolean) {
        val src = buildDisplayBitmap() ?: return
        // Copy before handing off to the worker thread so Retake/onDestroy cannot recycle it mid-encode.
        val bmp = src.copy(Bitmap.Config.ARGB_8888, false)
        if (src !== rawDocBitmap) src.recycle()
        val stamp = SimpleDateFormat("yyyyMMdd_HHmmss", Locale.US).format(Date())
        b.txtScanStatus.text = "Sending to PC…"
        Thread {
            val (name, bytes, mime) = try {
                if (asPdf) {
                    val pdf = PdfDocument()
                    val info = PdfDocument.PageInfo.Builder(bmp.width, bmp.height, 1).create()
                    val page = pdf.startPage(info)
                    page.canvas.drawBitmap(bmp, 0f, 0f, null)
                    pdf.finishPage(page)
                    val out = ByteArrayOutputStream()
                    pdf.writeTo(out)
                    pdf.close()
                    Triple("Scan_$stamp.pdf", out.toByteArray(), "application/pdf")
                } else {
                    val out = ByteArrayOutputStream()
                    bmp.compress(Bitmap.CompressFormat.PNG, 95, out)
                    Triple("Scan_$stamp.png", out.toByteArray(), "image/png")
                }
            } finally {
                bmp.recycle()
            }
            val ok = RustLinkSyncService.uploadBytesToPc(name, bytes, mime)
            runOnUiThread {
                if (isDestroyed || isFinishing) return@runOnUiThread
                Toast.makeText(
                    this,
                    if (ok) "Sent $name to PC" else "PC offline — connect first",
                    Toast.LENGTH_SHORT
                ).show()
                if (ok) finish() else b.txtScanStatus.text = "PC offline — reconnect and try again."
            }
        }.start()
    }

    override fun onDestroy() {
        rawDocBitmap?.recycle()
        rawDocBitmap = null
        runCatching { cameraProvider?.unbindAll() }
        runCatching { barcodeScanner?.close() }
        runCatching { analysisExec?.shutdownNow() }
        super.onDestroy()
    }
}

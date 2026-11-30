package app.omanote

import android.app.Activity
import android.net.Uri
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import com.google.mlkit.vision.common.InputImage
import com.google.mlkit.vision.text.TextRecognition
import com.google.mlkit.vision.text.latin.TextRecognizerOptions
import java.io.File

@InvokeArg
class RecognizeArgs {
  lateinit var path: String
}

/**
 * Text recognition with ML Kit's model for Latin scripts, which is part of the app:
 * nothing is downloaded and no image leaves the phone. Called only by src/ocr.rs.
 */
@TauriPlugin
class OcrPlugin(private val activity: Activity) : Plugin(activity) {
  @Command
  fun recognize(invoke: Invoke) {
    val file = File(invoke.parseArgs(RecognizeArgs::class.java).path)
    // Commands run on the main thread; decoding a photo there would freeze the app.
    Thread {
      try {
        val image = InputImage.fromFilePath(activity, Uri.fromFile(file))
        val recognizer = TextRecognition.getClient(TextRecognizerOptions.DEFAULT_OPTIONS)
        recognizer.process(image)
          .addOnSuccessListener { invoke.resolve(JSObject().put("text", it.text)) }
          .addOnFailureListener { invoke.reject(it.message ?: it.toString()) }
          .addOnCompleteListener { recognizer.close() }
      } catch (e: Exception) {
        invoke.reject(e.message ?: e.toString())
      }
    }.start()
  }
}

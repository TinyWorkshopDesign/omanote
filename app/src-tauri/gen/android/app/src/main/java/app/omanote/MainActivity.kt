package app.omanote

import android.graphics.Color
import android.os.Bundle
import android.os.Environment
import android.view.View
import androidx.activity.SystemBarStyle
import androidx.activity.enableEdgeToEdge
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat

class MainActivity : TauriActivity() {
  override fun onCreate(savedInstanceState: Bundle?) {
    // Android 15+ always draws apps edge to edge. The page does not know about
    // the system bars, so the web view is kept clear of the status bar, the
    // navigation bar, the camera cutout and the keyboard instead. The strip
    // behind the bars is dark, like the default Omarchy theme, with light icons.
    enableEdgeToEdge(
      statusBarStyle = SystemBarStyle.dark(Color.TRANSPARENT),
      navigationBarStyle = SystemBarStyle.dark(Color.TRANSPARENT),
    )
    super.onCreate(savedInstanceState)
    deleteCameraCopies()
    window.decorView.setBackgroundColor(Color.parseColor("#1a1b26"))
    val content = findViewById<View>(android.R.id.content)
    ViewCompat.setOnApplyWindowInsetsListener(content) { v, insets ->
      val bars = insets.getInsets(
        WindowInsetsCompat.Type.systemBars() or
          WindowInsetsCompat.Type.displayCutout() or
          WindowInsetsCompat.Type.ime()
      )
      v.setPadding(bars.left, bars.top, bars.right, bars.bottom)
      WindowInsetsCompat.CONSUMED
    }
  }

  /**
   * A photo taken from a note goes through a file that wry's file chooser never
   * deletes (RustWebChromeClient.createImageFile). The note has its own copy, so
   * the leftovers of earlier runs go.
   */
  private fun deleteCameraCopies() {
    getExternalFilesDir(Environment.DIRECTORY_PICTURES)
      ?.listFiles { f -> f.name.startsWith("JPEG_") && f.name.endsWith(".jpg") }
      ?.forEach { it.delete() }
  }
}

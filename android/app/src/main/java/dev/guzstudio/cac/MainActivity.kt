package dev.guzstudio.cac

import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import dev.guzstudio.cac.ui.CacApp

class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        enableEdgeToEdge()
        super.onCreate(savedInstanceState)
        setContent { CacApp(repository) }
    }

    /** Another app in front or a locked phone: nobody is looking at what the camera shows. A rotation is not that. */
    override fun onStop() {
        super.onStop()
        if (!isChangingConfigurations) repository.coreNow?.pauseCallCamera()
    }
}

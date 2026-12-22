package dev.guzstudio.cac

import android.app.Application
import android.content.Context
import dev.guzstudio.cac.data.CoreRepository

class CacApplication : Application() {
    lateinit var repository: CoreRepository
        private set

    override fun onCreate() {
        super.onCreate()
        repository = CoreRepository(this)
    }
}

val Context.repository: CoreRepository get() = (applicationContext as CacApplication).repository

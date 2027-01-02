package dev.guzstudio.cac.ui

import android.content.Context
import android.content.res.Configuration
import androidx.annotation.StringRes
import androidx.compose.runtime.staticCompositionLocalOf
import dev.guzstudio.cac.core.localeTag
import dev.guzstudio.cac.core.text
import dev.guzstudio.cac.core.textCount
import uniffi.cac_core.Locale

/** The core's catalog, and Android's resources in that same language: the person may read cac in another one than the phone's. */
class Texts(context: Context, val locale: Locale) {
    private val resources = context.createConfigurationContext(
        Configuration(context.resources.configuration).apply { setLocale(java.util.Locale.forLanguageTag(localeTag(this@Texts.locale))) },
    ).resources

    operator fun get(key: String): String = text(locale, key)
    fun count(key: String, count: Int): String = textCount(locale, key, count.toLong())
    fun resource(@StringRes id: Int): String = resources.getString(id)
}

val LocalTexts = staticCompositionLocalOf<Texts> { error("no texts provided") }

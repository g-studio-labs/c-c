package dev.guzstudio.cac

import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class TextKeysTest {
    // Gradle runs the tests from the module: android/app.
    private val catalogs = File("../../app/src/locales/en")
    private val sources = File("src/main/java")

    /**
     * Catches: a text named with a key the catalog does not have, which the
     * screen paints as it is («errors:fallback.generic»).
     */
    @Test
    fun everyTextNamedInTheScreensIsInTheCatalog() {
        val spaces = catalogs.listFiles().orEmpty().map { it.nameWithoutExtension }
        assertTrue("no catalogs in ${catalogs.absolutePath}", spaces.isNotEmpty())
        val keys = spaces.flatMapTo(HashSet()) { keysOf(File(catalogs, "$it.json").readText(), "$it:") }
        val named = Regex("\"((?:${spaces.joinToString("|")}):[A-Za-z0-9_.-]+)\"")
        val missing = sources.walk().filter { it.extension == "kt" }
            .flatMap { file -> named.findAll(file.readText()).map { "${file.name}: ${it.groupValues[1]}" } }
            .filterNot { said -> said.substringAfter(": ").let { it in keys || "${it}_one" in keys || "${it}_other" in keys } }
            .toList()
        assertEquals(emptyList<String>(), missing)
    }

    /** The paths of every text of a catalog. Read by hand: org.json is a stub in JVM tests. */
    private fun keysOf(json: String, root: String): List<String> {
        val token = Regex("\"((?:[^\"\\\\]|\\\\.)*)\"(\\s*:)?|[{}]")
        val path = ArrayList<String>()
        val found = ArrayList<String>()
        var name = ""
        for (match in token.findAll(json)) {
            when {
                match.value == "{" -> path.add(name)
                match.value == "}" -> path.removeAt(path.lastIndex)
                match.groupValues[2].isNotEmpty() -> {
                    name = match.groupValues[1]
                    found.add(root + (path.drop(1) + name).joinToString("."))
                }
            }
        }
        return found
    }
}

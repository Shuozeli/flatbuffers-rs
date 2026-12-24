// A small stand-in for the parts of kotlin.test that the upstream tests use.

package kotlin.test

annotation class Test

fun <T> assertEquals(expected: T, actual: T) {
    if (expected != actual) throw AssertionError("expected <$expected> but was <$actual>")
}

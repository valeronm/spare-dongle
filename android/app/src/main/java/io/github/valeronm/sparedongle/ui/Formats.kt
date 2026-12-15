package io.github.valeronm.sparedongle.ui

import java.util.Locale

internal const val FULL_PERCENT = 100

/** Identifiers keep Latin digits whatever the locale. */
fun latinFormat(format: String, vararg args: Any): String = String.format(Locale.ROOT, format, *args)

fun batteryBarIndex(percent: Int, bars: Int): Int =
    (percent.coerceIn(0, FULL_PERCENT) * (bars - 1) + FULL_PERCENT / 2) / FULL_PERCENT

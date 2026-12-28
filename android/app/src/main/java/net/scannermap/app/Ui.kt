package net.scannermap.app

import android.app.Activity
import android.content.Context
import android.content.res.ColorStateList
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.graphics.drawable.RippleDrawable
import android.view.Gravity
import android.view.View
import android.view.ViewGroup.LayoutParams.MATCH_PARENT
import android.view.ViewGroup.LayoutParams.WRAP_CONTENT
import android.view.WindowInsets
import android.widget.Button
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.Switch
import android.widget.TextView

/** The site's own night look, for the few screens the app draws itself. */
class Ui(private val c: Context) {
    val ground = 0xFF171B1E.toInt(); val panel = 0xFF1F2529.toInt(); val line = 0xFF353F45.toInt()
    val ink = 0xFFECEFE9.toInt(); val dim = 0xFFB3BDBD.toInt(); val amber = 0xFFF5A524.toInt(); val dark = 0xFF1D1400.toInt(); val bad = 0xFFFF8B85.toInt()
    fun dp(n: Int) = (n * c.resources.displayMetrics.density + 0.5f).toInt()

    fun column(vararg inside: View, gap: Int = 0): LinearLayout = LinearLayout(c).apply { orientation = LinearLayout.VERTICAL; inside.forEachIndexed { i, v -> addView(v, wide(top = if (i > 0) gap else 0)) } }
    fun wide(top: Int = 0) = LinearLayout.LayoutParams(MATCH_PARENT, WRAP_CONTENT).apply { topMargin = dp(top) }
    fun text(s: CharSequence, size: Float = 16f, colour: Int = ink, bold: Boolean = false) = TextView(c).apply { text = s; textSize = size; setTextColor(colour); setLineSpacing(0f, 1.12f); if (bold) typeface = Typeface.create("sans-serif-medium", Typeface.NORMAL) }
    fun title(s: String) = text(s, 27f, bold = true).apply { accessibilityHeading(this) }
    fun heading(s: String) = text(s, 18f, bold = true).apply { accessibilityHeading(this) }
    private fun accessibilityHeading(v: View) { v.isAccessibilityHeading = true }
    fun box(fill: Int, edge: Int? = null) = GradientDrawable().apply { setColor(fill); cornerRadius = dp(6).toFloat(); edge?.let { setStroke(dp(1), it) } }
    fun press(under: GradientDrawable) = RippleDrawable(ColorStateList.valueOf(0x33FFFFFF), under, null)
    fun button(s: String, main: Boolean = true, press: () -> Unit) = Button(c, null, 0).apply {
        text = s; isAllCaps = false; textSize = 16f; gravity = Gravity.CENTER; minHeight = dp(50); setPadding(dp(18), dp(8), dp(18), dp(8)); isClickable = true; isFocusable = true
        typeface = Typeface.create("sans-serif-medium", Typeface.NORMAL); setTextColor(if (main) dark else ink); background = press(if (main) box(amber) else box(panel, line)); setOnClickListener { press() }
    }
    fun icon(id: Int, colour: Int = amber) = ImageView(c).apply { setImageResource(id); imageTintList = ColorStateList.valueOf(colour); importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO }
    fun row(icon: Int, body: View, end: View? = null) = LinearLayout(c).apply {
        gravity = Gravity.TOP
        addView(icon(icon), LinearLayout.LayoutParams(dp(28), dp(28)).apply { marginEnd = dp(14) })
        addView(body, LinearLayout.LayoutParams(0, WRAP_CONTENT, 1f))
        end?.let { addView(it, LinearLayout.LayoutParams(WRAP_CONTENT, WRAP_CONTENT).apply { marginStart = dp(12) }) }
    }
    fun card(inside: View, edge: Int = line) = LinearLayout(c).apply { background = box(panel, edge); setPadding(dp(16), dp(16), dp(16), dp(16)); addView(inside, wide()) }
    fun switch(name: String, on: Boolean, change: (Boolean) -> Unit) = Switch(c).apply { isChecked = on; contentDescription = name; minHeight = dp(48); minWidth = dp(48); gravity = Gravity.TOP; setOnCheckedChangeListener { _, v -> change(v) } }
    /** A choice, opened by pressing it. */
    fun choice(name: String, value: String, press: () -> Unit) = LinearLayout(c).apply {
        gravity = Gravity.CENTER_VERTICAL; minimumHeight = dp(48); setPadding(dp(12), dp(6), dp(12), dp(6)); background = press(box(ground, line)); isClickable = true; isFocusable = true
        addView(text(name, 15f, dim), LinearLayout.LayoutParams(0, WRAP_CONTENT, 1f)); addView(text(value, 15f, bold = true).apply { gravity = Gravity.END }, LinearLayout.LayoutParams(0, WRAP_CONTENT, 1.3f))
        setOnClickListener { press() }
    }
    /** A page that scrolls, clear of the phone's own bars and keyboard. */
    fun page(a: Activity, inside: View) {
        inside.setPadding(dp(20), dp(24), dp(20), dp(28))
        val scroll = ScrollView(c).apply { setBackgroundColor(ground); isFillViewport = true; clipToPadding = false; addView(inside, MATCH_PARENT, WRAP_CONTENT) }
        a.setContentView(scroll)
        clearOfBars(scroll)
    }
    companion object {
        fun clearOfBars(v: View) = v.setOnApplyWindowInsetsListener { view, i ->
            if (android.os.Build.VERSION.SDK_INT >= 30) {
                val b = i.getInsets(WindowInsets.Type.systemBars() or WindowInsets.Type.displayCutout() or WindowInsets.Type.ime())
                view.setPadding(b.left, b.top, b.right, b.bottom); WindowInsets.CONSUMED
            } else @Suppress("DEPRECATION") { view.setPadding(i.systemWindowInsetLeft, i.systemWindowInsetTop, i.systemWindowInsetRight, i.systemWindowInsetBottom); i.consumeSystemWindowInsets() }
        }
    }
}

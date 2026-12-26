package dev.pill.app

import android.view.Menu
import android.view.MenuItem

/** What the page offers for the words selected in it (`setSelectionActions`). */
internal data class SelectionActions(val cite: Boolean, val vocab: Boolean) {
    companion object {
        val NONE = SelectionActions(cite = false, vocab = false)
    }
}

/**
 * The page's Cite and Add to vocabulary in the system's floating toolbar over selected words, beside Copy. The WebView
 * makes the toolbar and fills it; these two are put in when it starts, and again whenever the page says something else
 * while it is up (the handles dragged to other words). The WebView refills only its own groups, so an item stays once put
 * in, but never among them: `Menu.removeGroup` stops at the first item of another group, and what it leaves behind is
 * then there twice, Copy pushed out of sight. So Cite stands before every one of the WebView's and Add to vocabulary
 * after them all. Apart from the views, so each step is unit-tested. Main thread only.
 */
internal class SelectionToolbar(private val chosen: (String) -> Unit) {
    /** The toolbar that is up, as much of its `ActionMode` as this needs. */
    interface Mode {
        val menu: Menu
        fun invalidate()
        fun finish()
    }

    private var actions = SelectionActions.NONE
    private var mode: Mode? = null

    fun offer(next: SelectionActions) {
        actions = next
        fill()
    }

    fun started(mode: Mode) {
        this.mode = mode
        fill()
    }

    fun finished() {
        mode = null
    }

    private fun fill() {
        val mode = mode ?: return
        val cite = put(mode, actions.cite, R.id.selection_cite, R.string.selection_cite, 0, MenuItem.SHOW_AS_ACTION_ALWAYS, CITE)
        val vocab = put(mode, actions.vocab, R.id.selection_vocab, R.string.selection_vocab, Menu.CATEGORY_SECONDARY, MenuItem.SHOW_AS_ACTION_IF_ROOM, VOCAB)
        // Drawn again only when something changed.
        if (cite || vocab) mode.invalidate()
    }

    /** One item in the menu or out of it, never twice; whether that changed the menu. */
    private fun put(mode: Mode, offered: Boolean, id: Int, title: Int, order: Int, show: Int, action: String): Boolean {
        if ((mode.menu.findItem(id) != null) == offered) return false
        if (!offered) {
            mode.menu.removeItem(id)
            return true
        }
        mode.menu.add(Menu.NONE, id, order, title).apply {
            setShowAsAction(show)
            setOnMenuItemClickListener {
                // Told before the toolbar goes: the WebView lets go of the words with it.
                chosen(action)
                mode.finish()
                true
            }
        }
        return true
    }

    companion object {
        const val CITE = "cite"
        const val VOCAB = "vocab"
    }
}

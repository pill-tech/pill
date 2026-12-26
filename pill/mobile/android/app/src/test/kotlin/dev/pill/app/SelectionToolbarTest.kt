package dev.pill.app

import android.view.Menu
import android.view.MenuItem
import java.lang.reflect.Proxy
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/** The page's items in the WebView's floating toolbar: in once, out again, told before it closes. */
class SelectionToolbarTest {
    private class Item(val group: Int, val id: Int, val order: Int) {
        var show = -1
        var click: MenuItem.OnMenuItemClickListener? = null
        val proxy: MenuItem = Proxy.newProxyInstance(javaClass.classLoader, arrayOf(MenuItem::class.java)) { self, method, args ->
            when (method.name) {
                "setShowAsAction" -> { show = args[0] as Int; null }
                "setOnMenuItemClickListener" -> { click = args[0] as MenuItem.OnMenuItemClickListener; self }
                else -> error("MenuItem.${method.name}")
            }
        } as MenuItem
    }

    /** A toolbar with Android's own rules for its menu (`MenuBuilder`): put in by order, a group taken out by its first run. */
    private open class Bar : SelectionToolbar.Mode {
        val items = mutableListOf<Item>()
        val log = mutableListOf<String>()
        override val menu: Menu = Proxy.newProxyInstance(javaClass.classLoader, arrayOf(Menu::class.java)) { _, method, args ->
            when (method.name) {
                "findItem" -> items.firstOrNull { it.id == args[0] }?.proxy
                "removeItem" -> { items.removeAll { it.id == args[0] }; null }
                "add" -> put(Item(args[0] as Int, args[1] as Int, args[2] as Int)).proxy
                else -> error("Menu.${method.name}")
            }
        } as Menu

        fun put(item: Item) = item.also { items.add(items.indexOfLast { it.order <= item.order } + 1, it) }

        fun removeGroup(group: Int) {
            val at = items.indexOfFirst { it.group == group }
            while (at >= 0 && at < items.size && items[at].group == group) items.removeAt(at)
        }

        override fun invalidate() { log += "invalidate" }
        override fun finish() { log += "finish" }
        fun ids() = items.map { it.id }
        fun click(id: Int) = items.first { it.id == id }.run { click!!.onMenuItemClick(proxy) }
    }

    /** One the WebView fills: its default items (Copy, Share, Select all, Web search) again at every refresh. */
    private class WebBar(private val first: Int) : Bar() {
        init { refill() }

        private fun refill() {
            removeGroup(WEB)
            for (n in 0 until 4) put(Item(WEB, 100 + n, first + n))
        }

        override fun invalidate() {
            super.invalidate()
            refill()
        }
    }

    private val both = SelectionActions(cite = true, vocab = true)

    @Test
    fun whatWasOfferedBeforeTheToolbarOpenedIsInIt() {
        val bar = Bar()
        val toolbar = SelectionToolbar {}
        toolbar.offer(both)
        toolbar.started(bar)
        assertEquals(listOf(R.id.selection_cite, R.id.selection_vocab), bar.ids())
        assertEquals(listOf(MenuItem.SHOW_AS_ACTION_ALWAYS, MenuItem.SHOW_AS_ACTION_IF_ROOM), bar.items.map { it.show })
        assertEquals(listOf("invalidate"), bar.log)
    }

    @Test
    fun theHandlesDraggedToOtherWordsChangeItInPlaceAndNeverTwice() {
        val bar = Bar()
        val toolbar = SelectionToolbar {}
        toolbar.started(bar)
        assertEquals("nothing offered, nothing drawn again", emptyList<String>(), bar.log)
        toolbar.offer(both)
        toolbar.offer(both)
        toolbar.started(bar)
        assertEquals(listOf(R.id.selection_cite, R.id.selection_vocab), bar.ids())
        assertEquals(1, bar.log.size)
        toolbar.offer(SelectionActions(cite = true, vocab = false))
        assertEquals(listOf(R.id.selection_cite), bar.ids())
        toolbar.offer(SelectionActions.NONE)
        assertTrue(bar.items.isEmpty())
        assertEquals(3, bar.log.size)
    }

    @Test
    fun theWebViewsOwnItemsAreNeverSplitSoARefreshLeavesNoneTwice() {
        // Where its first item stands is the WebView's to choose: 1 (Copy, after Cut) before its sections, 10 with them.
        for (first in listOf(1, 10)) {
            val bar = WebBar(first)
            val toolbar = SelectionToolbar {}
            toolbar.started(bar)
            toolbar.offer(both)
            // The handles dragged: the WebView refreshes it itself.
            bar.invalidate()
            toolbar.offer(SelectionActions(cite = true, vocab = false))
            toolbar.offer(both)
            assertEquals(listOf(R.id.selection_cite, 100, 101, 102, 103, R.id.selection_vocab), bar.ids())
        }
    }

    @Test
    fun aPressIsToldBeforeTheToolbarCloses() {
        val bar = Bar()
        val toolbar = SelectionToolbar { bar.log += it }
        toolbar.offer(both)
        toolbar.started(bar)
        bar.log.clear()
        assertTrue(bar.click(R.id.selection_cite))
        assertTrue(bar.click(R.id.selection_vocab))
        assertEquals(listOf("cite", "finish", "vocab", "finish"), bar.log)
    }

    @Test
    fun aClosedToolbarIsLeftAlone() {
        val bar = Bar()
        val toolbar = SelectionToolbar {}
        toolbar.started(bar)
        toolbar.finished()
        toolbar.offer(both)
        assertTrue(bar.items.isEmpty() && bar.log.isEmpty())
    }

    private companion object {
        const val WEB = 7
    }
}

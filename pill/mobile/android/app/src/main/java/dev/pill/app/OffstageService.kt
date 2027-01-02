package dev.pill.app

import android.annotation.SuppressLint
import android.app.ActivityManager
import android.app.Service
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.ServiceConnection
import android.os.Binder
import android.os.Build
import android.os.Handler
import android.os.HandlerThread
import android.os.IBinder
import android.os.Looper
import android.os.Parcel
import android.os.ParcelFileDescriptor
import android.os.Process
import android.os.RemoteException
import android.os.SystemClock
import android.webkit.CookieManager
import android.webkit.JavascriptInterface
import android.webkit.RenderProcessGoneDetail
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebSettings
import android.webkit.WebView
import android.webkit.WebViewClient
import java.io.ByteArrayInputStream
import java.io.IOException
import java.util.concurrent.Executors
import java.util.concurrent.RejectedExecutionException

// The web view that is never shown, in a process of its own, `:offstage`, and the app's side of it. All of an app's web views
// share one renderer, so one made in the app's process would stop the app's own page with it: this one is made only there, and
// to stop it is to end that process, which takes its renderer with it. Who may have it, and for how long, is `OffstageDesk`'s.

/** What the two processes say to each other, each in one direction and waited for by neither. */
private object OffstageLine {
    const val NAME = "dev.pill.app.Offstage"
    /** App to view: who is told, then a pipe of the page to load. */
    const val RAISE = IBinder.FIRST_CALL_TRANSACTION
    /** App to view: a pipe of the script to run. */
    const val RUN = IBinder.FIRST_CALL_TRANSACTION + 1
    /** View to app: a pipe of what its page said. */
    const val SAID = IBinder.FIRST_CALL_TRANSACTION + 2
    /** View to app: its renderer went, or there was no making it: a word of `OffstageFault`'s. */
    const val LOST = IBinder.FIRST_CALL_TRANSACTION + 3

    /** Sends `code` with what `put` writes. False where nobody is there. */
    fun send(to: IBinder, code: Int, put: (Parcel) -> Unit): Boolean {
        val data = Parcel.obtain()
        return try {
            data.writeInterfaceToken(NAME)
            put(data)
            to.transact(code, data, null, IBinder.FLAG_ONEWAY)
        } catch (_: RemoteException) {
            false
        } finally {
            data.recycle()
        }
    }

    /**
     * Sends `code` with a pipe, after what `first` writes, and `text` down it: until it is read, or whoever reads is gone. Never
     * on a thread anything waits for.
     */
    fun sendText(to: IBinder, code: Int, text: String, first: (Parcel) -> Unit = {}) {
        try {
            val (read, write) = ParcelFileDescriptor.createPipe()
            val sent = read.use {
                send(to, code) { data ->
                    first(data)
                    read.writeToParcel(data, 0)
                }
            }
            if (sent) OffstagePipe.write(ParcelFileDescriptor.AutoCloseOutputStream(write), text) else write.close()
        } catch (_: IOException) {
            // Gone, or stopped halfway: the one is heard of as its process's end, the other as a time that is up.
        }
    }

    fun pipe(data: Parcel): ParcelFileDescriptor = ParcelFileDescriptor.CREATOR.createFromParcel(data)

    /** What comes down a pipe; null when it stops short or is more than `most` bytes. */
    fun text(pipe: ParcelFileDescriptor, most: Int): String? = try {
        OffstagePipe.read(ParcelFileDescriptor.AutoCloseInputStream(pipe), most)
    } catch (_: IOException) {
        null
    }

    /** One end of it: `on` has what was sent, on a binder thread, if it was sent by this app. */
    class End(private val on: (code: Int, data: Parcel) -> Unit) : Binder() {
        override fun onTransact(code: Int, data: Parcel, reply: Parcel?, flags: Int): Boolean {
            if (code !in RAISE..LOST) return super.onTransact(code, data, reply, flags)
            data.enforceInterface(NAME)
            if (getCallingUid() != Process.myUid()) throw SecurityException("Not this app")
            on(code, data)
            return true
        }
    }
}

/** The app's side: begins the view's process, and ends it. */
internal class OffstageProcess private constructor(private val app: Context) : OffstageDesk.Stage {
    /** Everything of the view is done here, and no command, nor the end of one, waits for the app's own thread or holds it up. */
    private val thread = Handler(HandlerThread("pill-offstage").apply { start() }.looper)
    private val out = Executors.newSingleThreadExecutor()
    private val back = Executors.newSingleThreadExecutor()
    private val desk = OffstageDesk(this)

    fun at(f: OffstageDesk.() -> Unit) {
        thread.post { desk.f() }
    }

    override fun after(ms: Long, then: () -> Unit) {
        thread.postDelayed(then, ms)
    }

    override fun raise(id: Long, page: String): OffstageDesk.View? {
        // Before this an app's two processes write in one folder of web views' files, which breaks both.
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.P) return null
        // None of another view's is left, so that the process is new, and this view the first and last in it.
        endProcess()
        val raised = Raised(id, page)
        val bound = try {
            app.bindService(Intent(app, OffstageService::class.java), raised, Context.BIND_AUTO_CREATE)
        } catch (_: SecurityException) {
            false
        }
        if (bound) return raised
        raised.unbind()
        return null
    }

    private inner class Raised(private val id: Long, private val page: String) : OffstageDesk.View, ServiceConnection {
        /** On `thread` alone. */
        private var view: IBinder? = null
        /** Set on `thread`, and read wherever something is still said. */
        @Volatile private var ended = false

        /** Where the view's process says things. */
        private val told = OffstageLine.End { code, data ->
            when (code) {
                OffstageLine.SAID -> {
                    val pipe = OffstageLine.pipe(data)
                    // Of a view that has ended nothing is read, nor is its pipe kept open behind what is.
                    if (ended) drop(pipe)
                    else back.execute { if (ended) drop(pipe) else OffstageLine.text(pipe, OffstageRules.SAID_MOST)?.let { said -> at { hear(id, said) } } }
                }
                OffstageLine.LOST -> {
                    val why = OffstageFault.of(data.readString()) ?: OffstageFault.DIED
                    at { lost(id, why) }
                }
            }
        }

        override fun onServiceConnected(name: ComponentName, service: IBinder) {
            thread.post {
                // Begun anew by the system, it is another process, with no page in it.
                if (ended || view != null) return@post
                view = service
                out.execute { OffstageLine.sendText(service, OffstageLine.RAISE, page) { it.writeStrongBinder(told) } }
            }
        }

        override fun onServiceDisconnected(name: ComponentName) = at { lost(id, OffstageFault.DIED) }

        override fun onBindingDied(name: ComponentName) = at { lost(id, OffstageFault.DIED) }

        override fun onNullBinding(name: ComponentName) = at { lost(id, OffstageFault.UNAVAILABLE) }

        override fun run(js: String) {
            val to = view ?: return
            out.execute { OffstageLine.sendText(to, OffstageLine.RUN, js) }
        }

        override fun end() {
            ended = true
            // Let go of first, or the system would begin it again.
            unbind()
            endProcess()
        }

        private fun drop(pipe: ParcelFileDescriptor) {
            runCatching { pipe.close() }
        }

        fun unbind() {
            runCatching { app.unbindService(this) }
        }
    }

    /**
     * Ends the view's process and waits until the system too has it as gone: a view asked for before that would be given to the one
     * that is ending. A few milliseconds, never more than `GONE_MOST_MS`, and never on the app's own thread.
     */
    private fun endProcess() {
        val name = "${app.packageName}:offstage"
        val running: ActivityManager? = app.getSystemService(ActivityManager::class.java)
        val until = SystemClock.uptimeMillis() + GONE_MOST_MS
        while (true) {
            val its = running?.runningAppProcesses.orEmpty().filter { it.processName == name && it.uid == Process.myUid() && it.pid != Process.myPid() }
            if (its.isEmpty() || SystemClock.uptimeMillis() > until) return
            its.forEach { Process.killProcess(it.pid) }
            SystemClock.sleep(GONE_POLL_MS)
        }
    }

    companion object {
        /** Killed, a process is gone in milliseconds; one that is not is waited for no longer than this. */
        private const val GONE_MOST_MS = 1_000L
        private const val GONE_POLL_MS = 10L
        private var made: OffstageProcess? = null

        /** The one there is: an activity made anew has the same, as there is but one such process. */
        @Synchronized
        fun of(context: Context): OffstageProcess = made ?: OffstageProcess(context.applicationContext).also { made = it }
    }
}

/** The view's side, in `:offstage` alone (`AndroidManifest.xml`): one web view for as long as the process lives. */
class OffstageService : Service() {
    private val main = Handler(Looper.getMainLooper())
    private val io = Executors.newSingleThreadExecutor()
    private val sayer = Executors.newSingleThreadExecutor()
    /** On the process's own main thread alone. */
    private var web: WebView? = null

    private val line = OffstageLine.End { code, data ->
        when (code) {
            OffstageLine.RAISE -> {
                val app = data.readStrongBinder()
                val pipe = OffstageLine.pipe(data)
                io.execute { OffstageLine.text(pipe, PAGE_MOST)?.let { page -> main.post { raise(app, page) } } }
            }
            OffstageLine.RUN -> {
                val pipe = OffstageLine.pipe(data)
                io.execute { OffstageLine.text(pipe, RUN_MOST)?.let { js -> main.post { web?.evaluateJavascript(js, null) } } }
            }
        }
    }

    override fun onBind(intent: Intent?): IBinder = line

    /** The app has let go of it, or is gone itself: nothing of this process is of use to anyone. */
    override fun onDestroy() {
        super.onDestroy()
        Process.killProcess(Process.myPid())
    }

    private fun raise(app: IBinder, page: String) {
        if (web != null) return
        web = try {
            view(app).apply { loadDataWithBaseURL(null, page, "text/html", "utf-8", null) }
        } catch (_: Exception) {
            // No WebView on this device, or one being updated just now.
            lost(app, OffstageFault.UNAVAILABLE)
            null
        }
    }

    private fun lost(app: IBinder, why: OffstageFault) {
        OffstageLine.send(app, OffstageLine.LOST) { it.writeString(why.word) }
    }

    /** A web view that loads nothing, keeps nothing and goes nowhere, with one way to say something and none of the app's. */
    @SuppressLint("SetJavaScriptEnabled")
    @Suppress("DEPRECATION")
    private fun view(app: IBinder): WebView {
        // Files of its own, never the app's web view's. Before the first web view of the process, or it throws.
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) WebView.setDataDirectorySuffix("offstage")
        CookieManager.getInstance().setAcceptCookie(false)
        return WebView(this).apply {
            settings.apply {
                javaScriptEnabled = true
                blockNetworkLoads = true
                blockNetworkImage = true
                allowFileAccess = false
                allowContentAccess = false
                allowFileAccessFromFileURLs = false
                allowUniversalAccessFromFileURLs = false
                databaseEnabled = false
                domStorageEnabled = false
                javaScriptCanOpenWindowsAutomatically = false
                setSupportMultipleWindows(false)
                setGeolocationEnabled(false)
                safeBrowsingEnabled = false
                cacheMode = WebSettings.LOAD_NO_CACHE
                mixedContentMode = WebSettings.MIXED_CONTENT_NEVER_ALLOW
                // A picture of a file is the same whatever size this device's words are.
                textZoom = 100
            }
            webViewClient = Shut(app)
            addJavascriptInterface(WayOut { said -> if (said.length <= OffstageRules.SAID_MOST) say(app, said) }, OffstageRules.WAY_OUT)
            layout(0, 0, 1, 1)
        }
    }

    private fun say(app: IBinder, said: String) {
        try {
            sayer.execute { OffstageLine.sendText(app, OffstageLine.SAID, said) }
        } catch (_: RejectedExecutionException) {
            // Ending.
        }
    }

    /** All that the page may call: what it says goes to the app, which takes it only with the view's own word (`OffstageDesk.hear`). */
    private class WayOut(private val on: (String) -> Unit) {
        @JavascriptInterface
        fun say(said: String?) {
            said?.let(on)
        }
    }

    private inner class Shut(private val app: IBinder) : WebViewClient() {
        override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest): Boolean = true

        override fun shouldInterceptRequest(view: WebView, request: WebResourceRequest): WebResourceResponse? =
            if (OffstageShut.lets(request.url?.scheme)) null else WebResourceResponse("text/plain", "utf-8", 403, "Forbidden", emptyMap(), ByteArrayInputStream(ByteArray(0)))

        /** Taken as seen, or the process would be ended by the system as one that crashed. */
        override fun onRenderProcessGone(view: WebView, detail: RenderProcessGoneDetail): Boolean {
            lost(app, OffstageFault.DIED)
            return true
        }
    }

    private companion object {
        /** The app's script and the little around it; and a file's text as JSON, where a byte may take six. */
        const val PAGE_MOST = OffstageRules.CODE_MOST + (64 shl 10)
        const val RUN_MOST = OffstageRules.TEXT_MOST * 6 + (64 shl 10)
    }
}

/** What the view may load: what it has in hand, and nothing from anywhere. */
internal object OffstageShut {
    fun lets(scheme: String?): Boolean = scheme.equals("data", ignoreCase = true) || scheme.equals("about", ignoreCase = true)
}

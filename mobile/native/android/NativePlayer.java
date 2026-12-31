package local.kumite.vesper;

import java.io.File;
import java.nio.charset.StandardCharsets;
import java.util.concurrent.ArrayBlockingQueue;

/** Owned by the application playback service, never by an Activity or WebView. */
public final class NativePlayer {
    public interface Listener {
        // Called from Rust workers. Marshal UI work to the main thread.
        void onEvent(byte[] json);
        void onExit(int result);
    }

    private static final ArrayBlockingQueue<byte[]> commands = new ArrayBlockingQueue<>(128);
    private static final byte[] shutdown = new byte[0];
    private static volatile Listener listener;
    private static boolean started;

    private NativePlayer() {}

    public static synchronized void start(File filesDir, Listener receiver) {
        if (started || receiver == null || !filesDir.isDirectory()) throw new IllegalStateException();
        System.loadLibrary("neisora");
        byte[] path = filesDir.getAbsolutePath().getBytes(StandardCharsets.UTF_8);
        started = true;
        listener = receiver;
        send("{\"action\":\"initialize\"}");
        new Thread(() -> {
            int result = 3;
            try {
                result = run(path);
            } finally {
                synchronized (NativePlayer.class) {
                    listener = null;
                    commands.clear();
                }
                receiver.onExit(result);
            }
        }, "neisora-backend").start();
    }

    public static synchronized boolean send(String json) {
        if (listener == null || json.isEmpty() || json.length() > 65536) return false;
        byte[] data = json.getBytes(StandardCharsets.UTF_8);
        return data.length <= 65536 && commands.offer(data);
    }

    public static synchronized void shutdown() {
        if (listener == null) return;
        listener = null;
        commands.clear();
        commands.offer(shutdown);
    }

    private static byte[] nextCommand() {
        try {
            byte[] data = commands.take();
            return data == shutdown ? null : data;
        } catch (InterruptedException interrupted) {
            Thread.currentThread().interrupt();
            return null;
        }
    }

    private static void onEvent(byte[] data) {
        Listener current = listener;
        if (current != null) current.onEvent(data);
    }

    private static native int run(byte[] root);
}

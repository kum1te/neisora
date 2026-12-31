import java.io.File;
import java.nio.charset.StandardCharsets;
import java.util.concurrent.LinkedBlockingQueue;
import java.util.concurrent.TimeUnit;
import local.kumite.vesper.NativePlayer;

public class BridgeTest {
    public static void main(String[] args) throws Exception {
        LinkedBlockingQueue<String> events = new LinkedBlockingQueue<>();
        NativePlayer.start(new File(args[0]), new NativePlayer.Listener() {
            public void onEvent(byte[] json) {
                events.add(new String(json, StandardCharsets.UTF_8));
            }
            public void onExit(int result) { events.add("exit:" + result); }
        });
        String query = "{\"action\":\"search\",\"query\":\"Тест 🎵\"}";
        try {
            if (NativePlayer.send("я".repeat(32769))) throw new AssertionError("size");
            if (!NativePlayer.send(query)) throw new AssertionError("rejected");
            if (!"{\"action\":\"initialize\"}".equals(events.poll(5, TimeUnit.SECONDS)))
                throw new AssertionError("initialization");
            if (!query.equals(events.poll(5, TimeUnit.SECONDS))) throw new AssertionError("UTF-8");
        } finally {
            NativePlayer.shutdown();
        }
        if (NativePlayer.send(query) || !"exit:0".equals(events.poll(5, TimeUnit.SECONDS)))
            throw new AssertionError("shutdown");
    }
}

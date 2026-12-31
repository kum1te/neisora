package local.kumite.vesper;

import android.app.Application;
import android.content.Intent;
import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.net.Uri;
import java.io.File;
import java.io.IOException;
import android.os.Handler;
import android.os.Looper;
import android.widget.Toast;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.concurrent.Executors;
import java.util.concurrent.ExecutorService;
import org.json.*;

public final class PlayerApp extends Application implements NativePlayer.Listener {
    final Handler main = new Handler(Looper.getMainLooper());
    final ExecutorService files = Executors.newSingleThreadExecutor();
    final ArrayList<JSONObject> feed = new ArrayList<>(), library = new ArrayList<>(), queue = new ArrayList<>();
    private ArrayList<JSONObject> pendingQueue, pendingLibrary;
    private long queuePlayback, view, account;
    private String pendingGeneration;
    private JSONObject pendingQueueState;
    boolean dynamic, canUndo, queueMore, shuffled;
    JSONObject lyrics;
    String lyricStatus = "";
    boolean lyricsLoading;
    double lyricOffset;
    String queueGeneration = "", title = "neisora", status = "", page = "local";
    JSONObject current;
    Bitmap cover;
    private String image = "";
    private int coverRank;
    String playerStatus = "";
    int index;
    long generation;
    double position, duration;
    double volume = 70;
    boolean paused = true, buffering, more;
    MainActivity screen;
    PlaybackService service;

    @Override public void onCreate() {
        super.onCreate();
        NativePlayer.start(getFilesDir(), this);
        command("local");
    }

    void notice(String message) {
        if (!message.isEmpty()) Toast.makeText(this, message, Toast.LENGTH_SHORT).show();
    }

    void command(String action, Object... pairs) {
        try {
            JSONObject request = new JSONObject().put("action", action);
            for (int i = 0; i < pairs.length; i += 2)
                request.put((String)pairs[i], pairs[i+1]);
            if (account > 0) request.put("account", Long.toString(account));
            if (!NativePlayer.send(request.toString())) notice("Плеер занят. Повторите действие.");
        } catch (JSONException ignored) { notice("Некорректная команда"); }
    }

    private Runnable pendingPlayback;
    void interruptPlayback() {
        pendingPlayback = null;
        command("stop");
    }
    void play(String action, Object... pairs) {
        if ("toggle".equals(action) && !paused && !buffering) {
            command("toggle");
            return;
        }
        pendingPlayback = () -> command(action, pairs);
        if (service == null) startForegroundService(new Intent(this, PlaybackService.class));
        else flushPlayback();
    }

    void flushPlayback() {
        Runnable task = pendingPlayback;
        pendingPlayback = null;
        if (task != null && service != null && service.requestFocus()) task.run();
    }

    void seek(double seconds) {
        command("seek", "value", Math.max(0, Math.min(duration, seconds)),
                "generation", Long.toString(generation));
    }

    @Override public void onEvent(byte[] json) {
        try {
            JSONObject event = new JSONObject(new String(json, StandardCharsets.UTF_8));
            main.post(() -> apply(event));
        } catch (JSONException ignored) { /* Never log provider data. */ }
    }

    @Override public void onExit(int result) {
        main.post(() -> {
            if (service != null) service.stopSelf();
            if (result != 0) notice("Не удалось запустить плеер");
        });
    }

    private static void append(ArrayList<JSONObject> rows, JSONArray items) {
        if (items == null) return;
        for (int i = 0; i < items.length(); i++) {
            JSONObject item = items.optJSONObject(i);
            if (item != null) rows.add(item);
        }
    }

    private void sections(JSONArray groups) {
        if (groups == null) return;
        for (int i = 0; i < groups.length(); i++) {
            JSONObject section = groups.optJSONObject(i);
            if (section != null) append(feed, section.optJSONArray("items"));
        }
    }

    private void artwork(JSONObject event) {
        String key = event.optString("key");
        int rank = event.optInt("priority")*2048 + event.optInt("size");
        if (key.isEmpty() || !image.equals(key) || rank <= coverRank) return;
        long track = generation, epoch = account;
        Uri uri = Uri.parse(event.optString("url"));
        if (!"file".equals(uri.getScheme()) || uri.getPath() == null) return;
        files.execute(() -> {
            try {
                File path = new File(uri.getPath()).getCanonicalFile();
                File root = new File(getFilesDir(),"local.kumite.vesper").getCanonicalFile();
                if (!new File(root,"local-art").equals(path.getParentFile()) &&
                    !new File(root,"remote-artwork").equals(path.getParentFile())) return;
                BitmapFactory.Options options = new BitmapFactory.Options();
                options.inJustDecodeBounds = true;
                BitmapFactory.decodeFile(path.getPath(),options);
                if (options.outWidth < 1 || options.outHeight < 1 ||
                    options.outWidth > 4096 || options.outHeight > 4096) return;
                options.inJustDecodeBounds = false;
                options.inSampleSize = 1;
                while (Math.max(options.outWidth,options.outHeight)/options.inSampleSize > 1024)
                    options.inSampleSize *= 2;
                Bitmap bitmap = BitmapFactory.decodeFile(path.getPath(),options);
                if (bitmap == null) return;
                main.post(() -> {
                    if (track != generation || epoch != account || !key.equals(image) || rank <= coverRank) return;
                    coverRank = rank;
                    cover = bitmap;
                    if (screen != null) screen.render(false);
                    if (service != null) service.refresh();
                });
            } catch (IOException ignored) { /* Artwork cache entry expired. */ }
        });
    }

    private void apply(JSONObject event) {
        String type = event.optString("type");
        JSONObject state = event.optJSONObject("state");
        if ("playback".equals(type)) state = event;
        long epoch = event.optLong("accountGeneration",
            state == null ? account : state.optLong("accountGeneration",account));
        if (epoch < account) return;
        if (epoch > account) {
            account = epoch;
            pendingQueue = pendingLibrary = null;
            pendingQueueState = null;
            feed.clear();
            library.clear();
            queue.clear();
            queueGeneration = "";
            current = null;
            cover = null;
            image = "";
            coverRank = 0;
            pendingPlayback = null;
            lyrics = null;
            lyricStatus = playerStatus = "";
            lyricsLoading = buffering = false;
            lyricOffset = position = duration = 0;
            paused = true;
            canUndo = queueMore = dynamic = shuffled = false;
        }
        long request = event.optLong("viewGeneration", view);
        if (request < view) return;
        if (request > view) {
            view = request;
            pendingLibrary = null;
        }
        long playback = event.optLong("playbackGeneration", generation);
        if ("playback".equals(type)) playback = event.optLong("generation", -1);
        if (playback < generation) return;
        if (playback > generation) {
            generation = playback;
            cover = null;
            image = "";
            coverRank = 0;
            playerStatus = "";
            lyrics = null;
            lyricStatus = "";
            lyricsLoading = false;
            lyricOffset = 0;
            pendingQueue = null;
            position = duration = 0;
            paused = true;
        }
        boolean rows = false;
        switch (type) {
            case "artwork":
                artwork(event);
                return;
            case "library-start":
                pendingLibrary = event.optBoolean("append") ? new ArrayList<>(library) : new ArrayList<>();
                return;
            case "library-chunk":
                if (pendingLibrary != null) append(pendingLibrary, event.optJSONArray("items"));
                return;
            case "library-end":
                if (pendingLibrary == null) return;
                library.clear();
                library.addAll(pendingLibrary);
                pendingLibrary = null;
                rows = true;
                break;
            case "queue-start":
                if (state == null) return;
                pendingQueue = new ArrayList<>();
                queuePlayback = playback;
                pendingGeneration = state.optString("queueGeneration");
                pendingQueueState = state;
                return;
            case "queue-chunk":
                if (pendingQueue != null) append(pendingQueue, event.optJSONArray("items"));
                return;
            case "queue-end":
                if (pendingQueue == null || queuePlayback != generation) return;
                queue.clear();
                queue.addAll(pendingQueue);
                pendingQueue = null;
                queueGeneration = pendingGeneration;
                state = pendingQueueState;
                pendingQueueState = null;
                rows = true;
                break;
            case "append-sections":
                sections(event.optJSONArray("sections"));
                rows = true;
                break;
        }
        if (state != null) {
            dynamic = state.optBoolean("dynamic",dynamic);
            canUndo = state.optBoolean("canUndoQueue",canUndo);
            queueMore = state.optBoolean("queueHasMore",queueMore);
            shuffled = state.optBoolean("shuffled",shuffled);
            if (state.has("lyrics")) lyrics = state.optJSONObject("lyrics");
            lyricStatus = state.optString("lyricsStatus",lyricStatus);
            lyricsLoading = state.optBoolean("lyricsLoading",lyricsLoading);
            lyricOffset = state.optDouble("lyricsOffset",lyricOffset);
            if (state.has("current")) {
                current = state.optJSONObject("current");
                if (current != null && current.length() == 0) current = null;
                String key = current == null ? "" : current.optString("image");
                if (!key.equals(image)) {
                    image = key;
                    coverRank = 0;
                    cover = null;
                    if (!image.isEmpty()) command("artwork","image",image,"large",true);
                }
            }
            if (state.has("playerStatus")) playerStatus = state.optString("playerStatus");
            if (state.has("status")) {
                status = state.optString("status");
                rows = true;
            }
            if (state.has("hasMore")) {
                more = state.optBoolean("hasMore");
                rows = true;
            }
            if (state.has("queueIndex")) {
                index = state.optInt("queueIndex");
                rows = true;
            }
            if (state.has("page") || state.has("sections")) {
                page = state.optString("page", page);
                title = state.optString("title", title);
                status = state.optString("status", "");
                if (state.has("sections")) {
                    feed.clear();
                    sections(state.optJSONArray("sections"));
                }
                more = "local".equals(page)
                    ? state.optInt("localLoaded") < state.optInt("localTotal")
                    : state.optBoolean("hasMore");
                rows = true;
            }
            if (state.has("notice")) notice(state.optString("notice"));
            position = state.optDouble("position", position);
            duration = state.optDouble("duration", duration);
            paused = state.optBoolean("paused", paused);
            volume = state.optDouble("volume",volume);
            buffering = state.optBoolean("buffering", buffering);
        }
        if (screen != null) screen.render(rows);
        if (service != null) service.refresh();
    }
}

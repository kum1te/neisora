package local.kumite.vesper;

import android.database.Cursor;
import android.net.Uri;
import android.provider.OpenableColumns;
import java.io.*;
import java.util.*;

final class MusicImport {
    static void start(PlayerApp app, List<Uri> selected) {
        app.command("local");
        app.notice("Копируем выбранные треки в neisora");
        app.files.execute(() -> {
            int imported = 0, paired = 0;
            Map<String,Uri> lyrics = new HashMap<>();
            Map<Uri,String> audio = new LinkedHashMap<>();
            for (Uri uri : selected) {
                try {
                    if (uri == null || !"content".equals(uri.getScheme())) continue;
                    String name = displayName(app,uri);
                    if (name.toLowerCase(Locale.ROOT).endsWith(".lrc"))
                        lyrics.put(name.substring(0,name.length()-4),uri);
                    else audio.put(uri,name);
                } catch (IOException | RuntimeException ignored) {
                    // Providers may revoke access. Never log document names or URIs.
                }
            }
            for (Map.Entry<Uri,String> entry : audio.entrySet()) {
                try {
                    String name = entry.getValue();
                    File file = copy(app,entry.getKey(),name);
                    imported++;
                    Uri lrc = lyrics.get(name.substring(0,name.lastIndexOf('.')));
                    if (lrc != null) {
                        String stem = file.getName().substring(0,file.getName().lastIndexOf('.'));
                        transfer(app,lrc,new File(file.getParentFile(),stem+".lrc"),512*1024);
                        paired++;
                    }
                } catch (IOException | RuntimeException ignored) {
                    // Report aggregate counts without exposing provider metadata.
                }
            }
            String result = "Добавлено треков: " + imported + " из " + audio.size()
                    + (lyrics.isEmpty() ? "" : ". Текстов: " + paired);
            app.main.post(() -> {
                app.command("scan-local");
                app.notice(result);
            });
        });
    }

    private static String displayName(PlayerApp app, Uri uri) throws IOException {
        String name;
        try (Cursor c = app.getContentResolver().query(uri,
                new String[]{OpenableColumns.DISPLAY_NAME},null,null,null)) {
            if (c == null || !c.moveToFirst()) throw new IOException();
            name = c.getString(0);
        }
        if (name == null || name.length() > 512) throw new IOException();
        return name;
    }

    private static File copy(PlayerApp app, Uri uri, String name) throws IOException {
        int dot = name.lastIndexOf('.');
        if (dot <= 0) throw new IOException();
        String suffix = name.substring(dot+1).toLowerCase(Locale.ROOT);
        if (!suffix.matches("mp3|flac|m4a|mp4|ogg|opus|wav|aac|aif|aiff|wv|ape")) throw new IOException();
        String stem = name.substring(0,Math.min(dot,54)).replaceAll("[^\\p{L}\\p{N} _()-]", "_").trim();
        if (stem.isEmpty()) stem = "Track";
        File folder = new File(app.getFilesDir(),"Music");
        if (!folder.isDirectory() && !folder.mkdirs()) throw new IOException();
        File target = new File(folder,stem+"."+suffix);
        String prefix = stem+".";
        File[] matches = folder.listFiles((dir,filename) -> filename.startsWith(prefix));
        if (matches == null) throw new IOException();
        if (matches.length > 0) target = new File(folder,stem+"-"+UUID.randomUUID()+"."+suffix);
        transfer(app,uri,target,512L*1024*1024);
        return target;
    }

    private static void transfer(PlayerApp app, Uri uri, File target, long limit) throws IOException {
        File folder = target.getParentFile();
        File temp = File.createTempFile("import-", ".part", app.getCacheDir());
        try {
            try (InputStream in = app.getContentResolver().openInputStream(uri);
                 OutputStream out = new FileOutputStream(temp)) {
                if (in == null) throw new IOException();
                byte[] buffer = new byte[65536];
                long total = 0;
                for (int n; (n = in.read(buffer)) != -1;) {
                    total += n;
                    if (n == 0 || total > limit || folder.getUsableSpace() < 64L*1024*1024)
                        throw new IOException();
                    out.write(buffer,0,n);
                }
                if (total == 0) throw new IOException();
            }
            if (target.exists() || !temp.renameTo(target)) throw new IOException();
        } finally { temp.delete(); }
    }
}

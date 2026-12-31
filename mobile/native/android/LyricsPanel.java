package local.kumite.vesper;

import android.content.Context;
import android.view.*;
import android.widget.*;
import java.util.Locale;
import org.json.*;

final class LyricsPanel extends LinearLayout {
    private final PlayerApp app;
    private final ListView list;
    private final TextView offset, message;
    private final Lines adapter = new Lines();
    private JSONObject document;
    private JSONArray lines;
    private long generation = -1;
    private int current = -1;
    private boolean manual;

    LyricsPanel(Context context, PlayerApp player) {
        super(context);
        app = player;
        setOrientation(VERTICAL);
        message = new TextView(context);
        message.setGravity(Gravity.CENTER);
        message.setTextSize(15);
        addView(message,new LayoutParams(-1,0,1));
        list = new ListView(context);
        list.setDivider(null);
        list.setAdapter(adapter);
        list.setOnItemClickListener((parent,v,i,id) -> {
            if (generation == app.generation && lines != null && app.duration > 0) {
                app.seek(lines.optJSONObject(i).optDouble("time")+app.lyricOffset);
                manual = false;
            }
        });
        list.setOnScrollListener(new AbsListView.OnScrollListener() {
            public void onScrollStateChanged(AbsListView v, int state) {
                if (state == SCROLL_STATE_TOUCH_SCROLL) manual = true;
            }
            public void onScroll(AbsListView v, int first, int count, int total) {}
        });
        addView(list,new LayoutParams(-1,0,1));
        LinearLayout tools = new LinearLayout(context);
        tools.addView(action("−0,5", "Текст раньше", () -> adjust(-0.5)));
        offset = action("0 с","Сбросить смещение", () -> app.command("lyric-offset"));
        tools.addView(offset);
        tools.addView(action("+0,5","Текст позже", () -> adjust(0.5)));
        tools.addView(action("↻","Обновить текст", () -> app.command("lyrics","refresh",true)));
        addView(tools);
    }

    private TextView action(String title,String description,Runnable click) {
        TextView view = new TextView(getContext());
        view.setText(title);
        view.setContentDescription(description);
        view.setGravity(Gravity.CENTER);
        view.setTextColor(0xffd5c6ff);
        view.setLayoutParams(new LayoutParams(0,Math.round(48*getResources().getDisplayMetrics().density),1));
        view.setOnClickListener(v -> { if (generation == app.generation) click.run(); });
        return view;
    }

    boolean scrolled() { return list.canScrollVertically(-1); }

    private void adjust(double amount) {
        if (lines != null) app.command("lyric-offset","delta",amount);
    }

    void showTrack() {
        generation = app.generation;
        manual = false;
        current = -1;
        if (app.lyrics == null && !app.lyricsLoading) app.command("lyrics");
        refresh();
    }

    void refresh() {
        if (generation != app.generation) {
            showTrack();
            return;
        }
        if (document != app.lyrics) {
            document = app.lyrics;
            lines = document != null && document.optBoolean("synced") ? document.optJSONArray("lines") : null;
            if (lines != null && lines.length() == 0) lines = null;
            current = -1;
            manual = false;
            adapter.notifyDataSetChanged();
            list.setSelection(0);
        }
        boolean empty = adapter.getCount()==0;
        message.setVisibility(empty ? VISIBLE : GONE);
        list.setVisibility(empty ? GONE : VISIBLE);
        if (empty) message.setText(app.lyricsLoading || app.lyricStatus.isEmpty()
            ? "Загрузка текста…" : app.current != null && "local".equals(app.current.optString("source"))
                ? "Добавьте .lrc вместе с аудиофайлом под тем же именем" : app.lyricStatus);
        for (int i=0;i<3;i++) ((ViewGroup)offset.getParent()).getChildAt(i)
                .setVisibility(lines == null ? GONE : VISIBLE);
        if (lines == null) return;
        offset.setText(String.format(Locale.getDefault(),"%.1f с",app.lyricOffset));
        int lo=0, hi=lines.length();
        while (lo<hi) {
            int mid=(lo+hi)>>>1;
            if (lines.optJSONObject(mid).optDouble("time") <= app.position-app.lyricOffset+0.08) lo=mid+1;
            else hi=mid;
        }
        if (current != lo-1) {
            current = lo-1;
            adapter.notifyDataSetChanged();
            if (!manual && current >= 0) list.setSelectionFromTop(current,list.getHeight()/3);
        }
    }

    private final class Lines extends BaseAdapter {
        public int getCount() {
            if (lines != null) return lines.length();
            return document != null && !document.optString("plain").isEmpty() ? 1 : 0;
        }
        public String getItem(int i) {
            return lines == null ? document.optString("plain") : lines.optJSONObject(i).optString("text");
        }
        public long getItemId(int i) { return i; }
        public View getView(int i, View reuse, ViewGroup parent) {
            TextView t = reuse == null ? new TextView(getContext()) : (TextView)reuse;
            int p = Math.round(12*getResources().getDisplayMetrics().density);
            t.setPadding(p,p,p,p);
            t.setTextSize(19);
            t.setTextColor(i == current ? 0xffd5c6ff : 0xffb9b4c6);
            t.setText(getItem(i));
            return t;
        }
    }
}

package local.kumite.vesper;

import android.app.Activity;
import android.content.*;
import android.graphics.*;
import android.graphics.drawable.GradientDrawable;
import android.net.Uri;
import android.os.Bundle;
import android.view.*;
import android.view.inputmethod.*;
import android.widget.*;
import java.util.*;
import org.json.JSONObject;

public final class MainActivity extends Activity {
    private static final int INK = 0xfff4f3f6, DIM = 0xffb9b4c6, LILAC = 0xffd5c6ff;
    private PlayerApp app;
    private LinearLayout home, full, mini;
    private TextView heading, status, miniTitle, name, artist, times, play, smallPlay, more, queueButton;
    private EditText search;
    private SeekBar seek;
    private ListView list, queue;
    private Rows tracks, queued;
    private boolean dragging;
    private long seeking;
    private float downX, downY;
    private int gesture;

    private int dp(int n) { return Math.round(n * getResources().getDisplayMetrics().density); }
    private LinearLayout box(int direction) {
        LinearLayout l = new LinearLayout(this);
        l.setOrientation(direction);
        l.setGravity(Gravity.CENTER_VERTICAL);
        return l;
    }
    private void add(LinearLayout parent, View v, int height) {
        parent.addView(v, -1, height < 0 ? height : dp(height));
    }
    private void flex(LinearLayout parent, View child) {
        boolean row = parent.getOrientation() == LinearLayout.HORIZONTAL;
        parent.addView(child, new LinearLayout.LayoutParams(row ? 0 : -1, row ? -1 : 0, 1));
    }
    private TextView label(String text, int size, int color) {
        TextView t = new TextView(this);
        t.setText(text);
        t.setTextSize(size);
        t.setTextColor(color);
        t.setGravity(Gravity.CENTER_VERTICAL);
        t.setPadding(dp(8),dp(4),dp(8),dp(4));
        t.setEllipsize(android.text.TextUtils.TruncateAt.END);
        t.setMaxLines(1);
        return t;
    }
    private TextView button(String text, String description, Runnable click) {
        TextView t = label(text, 16, LILAC);
        t.setGravity(Gravity.CENTER);
        t.setMinWidth(dp(48));
        t.setContentDescription(description);
        t.setOnClickListener(v -> click.run());
        t.setBackgroundResource(android.R.drawable.list_selector_background);
        return t;
    }
    private void open(boolean expanded) {
        home.setVisibility(expanded ? View.GONE : View.VISIBLE);
        full.setVisibility(expanded ? View.VISIBLE : View.GONE);
        queue.setVisibility(View.GONE);
        cover.setVisibility(View.VISIBLE);
        queueButton.setText("Очередь");
        if (expanded) getSystemService(InputMethodManager.class).hideSoftInputFromWindow(search.getWindowToken(),0);
    }
    private View cover;
    private ImageView artwork;
    private Bitmap shownCover;
    private void toggleQueue() {
        boolean show = queue.getVisibility() != View.VISIBLE;
        queue.setVisibility(show ? View.VISIBLE : View.GONE);
        cover.setVisibility(show ? View.GONE : View.VISIBLE);
        queueButton.setText(show ? "Обложка" : "Очередь");
        if (show) queue.setSelection(app.index);
    }

    @Override public void onCreate(Bundle state) {
        super.onCreate(state);
        app = (PlayerApp)getApplication();
        FrameLayout root = new FrameLayout(this);
        root.setBackgroundColor(0xff0c0d10);
        root.setOnApplyWindowInsetsListener((v, insets) -> {
            v.setPadding(dp(12)+insets.getSystemWindowInsetLeft(), insets.getSystemWindowInsetTop(),
                dp(12)+insets.getSystemWindowInsetRight(), insets.getSystemWindowInsetBottom());
            return insets;
        });
        root.addView(home = box(LinearLayout.VERTICAL));
        root.addView(full = box(LinearLayout.VERTICAL));
        setContentView(root);
        LinearLayout top = box(LinearLayout.HORIZONTAL);
        TextView brand = label("neisora",24,LILAC);
        brand.setTypeface(Typeface.DEFAULT_BOLD);
        flex(top, brand);
        top.addView(button("+ Файлы","Импортировать аудио",this::pick),-2,-1);
        add(home,top,54);
        search = new EditText(this);
        search.setSingleLine();
        search.setHint("Поиск в YouTube Music");
        search.setTextSize(16);
        search.setImeOptions(EditorInfo.IME_ACTION_SEARCH);
        search.setOnEditorActionListener((v, action, event) -> {
            String q = v.getText().toString().trim();
            if (q.isEmpty()) return false;
            app.command("search","query",q);
            getSystemService(InputMethodManager.class).hideSoftInputFromWindow(v.getWindowToken(),0);
            return true;
        });
        add(home,search,50);
        add(home,heading = label("",21,INK),42);
        status = label("",14,DIM);
        status.setMaxLines(3);
        add(home,status,-2);
        list = new ListView(this);
        list.setDivider(null);
        list.setAdapter(tracks = new Rows(false));
        list.setOnItemClickListener((parent, v, i, id) -> {
            JSONObject item = tracks.getItem(i);
            String key = item.optString("key");
            if (item.optBoolean("opensPlayback") || "song".equals(item.optString("kind"))) {
                app.play("play","key",key);
                open(true);
            } else app.command("browse","key",key);
        });
        flex(home,list);
        add(home,more = button("Показать ещё","Ещё",() ->
            app.command("local".equals(app.page) ? "more-local" : "more-feed")),48);
        mini = box(LinearLayout.HORIZONTAL);
        GradientDrawable bg = new GradientDrawable();
        bg.setColor(0xff302b40);
        bg.setCornerRadius(dp(18));
        mini.setBackground(bg);
        mini.setOnClickListener(v -> open(true));
        flex(mini,miniTitle = label("",15,INK));
        mini.addView(smallPlay = button("▶","Воспроизведение",this::toggle),dp(50),-1);
        mini.addView(button("▶|","Следующий",() -> app.play("next")),dp(50),-1);
        add(home,mini,60);
        LinearLayout nav = box(LinearLayout.HORIZONTAL);
        flex(nav,button("Главная","Главная",() -> app.command("home")));
        flex(nav,button("Обзор","Обзор",() -> app.command("overview")));
        flex(nav,button("Мои треки","На устройстве",() -> app.command("local")));
        add(home,nav,54);

        LinearLayout bar = box(LinearLayout.HORIZONTAL);
        bar.addView(button("⌄","Свернуть",() -> open(false)),dp(52),-1);
        flex(bar,label("Сейчас играет",16,INK));
        bar.addView(queueButton = button("Очередь","Открыть или закрыть очередь",this::toggleQueue),-2,-1);
        add(full,bar,54);
        TextView art = label("n.",86,INK);
        art.setGravity(Gravity.CENTER);
        art.setTypeface(Typeface.DEFAULT_BOLD);
        GradientDrawable gradient = new GradientDrawable(GradientDrawable.Orientation.TL_BR,
                new int[]{0xff755783,0xff463860,0xff201931});
        gradient.setCornerRadius(dp(26));
        art.setBackground(gradient);
        FrameLayout surface = new FrameLayout(this);
        surface.addView(art);
        artwork = new ImageView(this);
        artwork.setScaleType(ImageView.ScaleType.FIT_CENTER);
        surface.addView(artwork);
        flex(full,cover = surface);
        queue = new ListView(this);
        queue.setAdapter(queued = new Rows(true));
        queue.setOnItemClickListener((parent,v,i,id) -> {
            app.play("select","index",i,"generation",app.queueGeneration);
            toggleQueue();
        });
        flex(full,queue);
        add(full,name = label("",23,INK),48);
        add(full,artist = label("",16,DIM),32);
        seek = new SeekBar(this);
        seek.setMax(10000);
        seek.setProgressTintList(android.content.res.ColorStateList.valueOf(LILAC));
        seek.setOnSeekBarChangeListener(new SeekBar.OnSeekBarChangeListener() {
            public void onStartTrackingTouch(SeekBar s) { dragging = true; seeking = app.generation; }
            public void onStopTrackingTouch(SeekBar s) {
                dragging = false;
                if (seeking == app.generation) app.seek(s.getProgress()*app.duration/10000);
            }
            public void onProgressChanged(SeekBar s,int progress,boolean user) {
                if (user) times.setText(time(progress*app.duration/10000)+" / "+time(app.duration));
            }
        });
        add(full,seek,48);
        add(full,times = label("",14,DIM),28);
        LinearLayout transport = box(LinearLayout.HORIZONTAL);
        flex(transport,button("|◀","Предыдущий",() -> app.play("previous")));
        flex(transport,play = button("▶","Воспроизведение",this::toggle));
        play.setTextSize(30);
        flex(transport,button("▶|","Следующий",() -> app.play("next")));
        add(full,transport,76);
        LinearLayout options = box(LinearLayout.HORIZONTAL);
        flex(options,button("Повтор","Повтор",() -> choose(true)));
        flex(options,button("Таймер","Таймер сна",() -> choose(false)));
        add(full,options,48);
        open(state != null && state.getBoolean("expanded"));
    }

    private void choose(boolean repeat) {
        String[] items = repeat ? new String[]{"Выключить","Всю очередь","Один трек"}
            : new String[]{"Выключить","До конца трека","15 минут","30 минут","60 минут"};
        new android.app.AlertDialog.Builder(this).setTitle(repeat ? "Повтор" : "Таймер сна")
            .setItems(items,(d,i) -> {
                if (repeat) app.command("repeat-mode","mode",new String[]{"off","all","one"}[i]);
                else app.command("sleep","mode",i==0?"off":i==1?"track":"minutes",
                    "minutes",new int[]{0,0,15,30,60}[i]);
            }).show();
    }
    private void toggle() { app.play("toggle"); }

    private boolean inside(View view, MotionEvent e) {
        Rect rect = new Rect();
        return view.getGlobalVisibleRect(rect) && rect.contains((int)e.getRawX(),(int)e.getRawY());
    }
    @Override public boolean dispatchTouchEvent(MotionEvent e) {
        int action = e.getActionMasked();
        if (action == MotionEvent.ACTION_DOWN) {
            downX = e.getRawX();
            downY = e.getRawY();
            gesture = inside(mini,e) ? -1 : inside(full,e) && !inside(seek,e)
                && !(inside(queue,e) && queue.canScrollVertically(-1)) ? 1 : 0;
        } else if (action == MotionEvent.ACTION_CANCEL || e.getPointerCount() > 1) gesture = 0;
        else if (gesture != 0 && (action == MotionEvent.ACTION_MOVE || action == MotionEvent.ACTION_UP)) {
            float dy = gesture*(e.getRawY()-downY), dx = Math.abs(e.getRawX()-downX);
            if (dy < -dp(12) || dx > Math.max(dp(12),dy)) gesture = 0;
            else if (dy > dp(56) && dy > dx*1.4) {
                MotionEvent cancel = MotionEvent.obtain(e);
                cancel.setAction(MotionEvent.ACTION_CANCEL);
                super.dispatchTouchEvent(cancel);
                cancel.recycle();
                open(gesture < 0);
                gesture = 0;
                return true;
            }
        }
        return super.dispatchTouchEvent(e);
    }
    @Override protected void onResume() { super.onResume(); app.screen = this; render(true); }
    @Override protected void onPause() { app.screen = null; super.onPause(); }
    @Override protected void onSaveInstanceState(Bundle out) {
        out.putBoolean("expanded",full.getVisibility()==View.VISIBLE);
        super.onSaveInstanceState(out);
    }
    @Override public void onBackPressed() {
        if (queue.getVisibility()==View.VISIBLE) toggleQueue();
        else if (full.getVisibility()==View.VISIBLE) open(false);
        else if (!"local".equals(app.page)) app.command("local");
        else super.onBackPressed();
    }
    static String time(double seconds) {
        return String.format(Locale.ROOT,"%d:%02d",(int)seconds/60,(int)seconds%60);
    }

    void render(boolean rows) {
        if (rows) {
            heading.setText(app.title);
            status.setText(app.status);
            status.setVisibility(app.status.isEmpty()?View.GONE:View.VISIBLE);
            more.setVisibility(app.more?View.VISIBLE:View.GONE);
            tracks.notifyDataSetChanged();
            queued.notifyDataSetChanged();
        }
        JSONObject track = app.current;
        mini.setVisibility(track == null ? View.GONE : View.VISIBLE);
        String title = track == null ? "Загрузка…" : track.optString("title");
        miniTitle.setText(title);
        name.setText(title);
        artist.setText(!app.playerStatus.isEmpty() ? app.playerStatus : track == null ? "" : track.optString("subtitle"));
        if (shownCover != app.cover) {
            shownCover = app.cover;
            artwork.setBackgroundColor(shownCover == null ? Color.TRANSPARENT : 0xff0c0d10);
            artwork.setImageBitmap(shownCover);
        }
        String symbol = app.buffering ? "…" : app.paused ? "▶" : "Ⅱ";
        smallPlay.setText(symbol);
        play.setText(symbol);
        seek.setEnabled(app.duration > 0);
        if (!dragging) {
            seek.setProgress(app.duration > 0 ? (int)(10000*app.position/app.duration) : 0);
            times.setText(time(app.position)+" / "+time(app.duration));
        }
    }

    private final class Rows extends BaseAdapter {
        final boolean isQueue;
        Rows(boolean isQueue) { this.isQueue = isQueue; }
        List<JSONObject> data() { return isQueue ? app.queue : "local".equals(app.page) ? app.library : app.feed; }
        public int getCount() { return data().size(); }
        public JSONObject getItem(int i) { return data().get(i); }
        public long getItemId(int i) { return i; }
        public View getView(int i, View reuse, ViewGroup parent) {
            LinearLayout row = (LinearLayout)reuse;
            if (row == null) {
                row = box(LinearLayout.VERTICAL);
                row.setMinimumHeight(dp(64));
                add(row,label("",16,INK),30);
                add(row,label("",13,DIM),25);
            }
            JSONObject item = getItem(i);
            TextView title = (TextView)row.getChildAt(0);
            title.setText(item.optString("title"));
            title.setTextColor(isQueue && i==app.index ? LILAC : INK);
            ((TextView)row.getChildAt(1)).setText(item.optString("subtitle"));
            return row;
        }
    }

    private void pick() {
        Intent intent = new Intent(Intent.ACTION_OPEN_DOCUMENT).setType("audio/*")
            .addCategory(Intent.CATEGORY_OPENABLE).putExtra(Intent.EXTRA_ALLOW_MULTIPLE,true);
        startActivityForResult(intent,1);
    }
    @Override protected void onActivityResult(int request,int result,Intent data) {
        super.onActivityResult(request,result,data);
        if (request!=1 || result!=RESULT_OK || data==null) return;
        ArrayList<Uri> selected = new ArrayList<>();
        ClipData clips = data.getClipData();
        if (clips != null) {
            for (int i=0;i<Math.min(100,clips.getItemCount());i++) selected.add(clips.getItemAt(i).getUri());
        } else if (data.getData()!=null) selected.add(data.getData());
        MusicImport.start(app,selected);
    }
}

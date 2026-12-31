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
import org.json.JSONArray;

public final class MainActivity extends Activity {
    private static final int INK = 0xfff4f3f6, DIM = 0xffb9b4c6, LILAC = 0xffd5c6ff;
    private PlayerApp app;
    private LinearLayout home, full, mini;
    private TextView heading, status, miniTitle, name, artist, times, play, smallPlay, more, queueButton;
    private EditText search;
    private SeekBar seek;
    private ListView list, queue;
    private Rows tracks, queued;
    private LyricsPanel lyrics;
    private TextView lyricsButton, queueMenu;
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
        queueMenu.setVisibility(View.GONE);
        lyrics.setVisibility(View.GONE);
        lyricsButton.setText("Текст");
        cover.setVisibility(View.VISIBLE);
        queueButton.setText("Очередь");
        if (expanded) getSystemService(InputMethodManager.class).hideSoftInputFromWindow(search.getWindowToken(),0);
    }
    private View cover;
    private ImageView artwork;
    private Bitmap shownCover;
    private void toggleQueue() {
        boolean show = queue.getVisibility() != View.VISIBLE;
        lyrics.setVisibility(View.GONE);
        lyricsButton.setText("Текст");
        queue.setVisibility(show ? View.VISIBLE : View.GONE);
        queueMenu.setVisibility(show ? View.VISIBLE : View.GONE);
        cover.setVisibility(show ? View.GONE : View.VISIBLE);
        queueButton.setText(show ? "Обложка" : "Очередь");
        if (show) queue.setSelection(app.index);
    }

    private void toggleLyrics() {
        boolean show = lyrics.getVisibility() != View.VISIBLE;
        if (queue.getVisibility() == View.VISIBLE) toggleQueue();
        cover.setVisibility(show ? View.GONE : View.VISIBLE);
        lyrics.setVisibility(show ? View.VISIBLE : View.GONE);
        lyricsButton.setText(show ? "Обложка" : "Текст");
        if (show) lyrics.showTrack();
    }

    private void menu(String title, LinkedHashMap<String,Runnable> items) {
        if (items.isEmpty()) return;
        String[] names = items.keySet().toArray(new String[0]);
        new android.app.AlertDialog.Builder(this).setTitle(title)
            .setItems(names, (dialog,i) -> items.get(names[i]).run()).show();
    }

    private void queueActions() {
        String token = app.queueGeneration;
        LinkedHashMap<String,Runnable> items = new LinkedHashMap<>();
        if (app.queueMore) items.put("Загрузить ещё", () -> app.command("more-queue","generation",token));
        if (!app.dynamic && app.queue.size()>1)
            items.put(app.shuffled ? "Вернуть порядок" : "Перемешать", () -> {
                if (token.equals(app.queueGeneration)) app.command("shuffle");
            });
        if (app.index+1 < app.queue.size())
            items.put("Очистить после текущего", () -> app.command("clear-following","generation",token));
        if (app.canUndo) items.put("Отменить изменение", () -> {
            if (token.equals(app.queueGeneration)) app.command("undo-queue");
        });
        if (items.isEmpty()) app.notice("Нет доступных действий");
        else menu("Очередь",items);
    }

    private boolean rowActions(boolean inQueue, int i) {
        JSONObject item = (inQueue ? queued : tracks).getItem(i);
        String token = app.queueGeneration, key = item.optString("key");
        LinkedHashMap<String,Runnable> items = new LinkedHashMap<>();
        if (!inQueue && "song".equals(item.optString("kind"))) {
            items.put("Слушать следующим", () -> enqueue(key,true));
            items.put("В конец очереди", () -> enqueue(key,false));
        } else if (inQueue && i > app.index) {
            int next = app.index+1;
            if (i > next) items.put("Слушать следующим", () ->
                app.command("move-queued","from",i,"to",next,"generation",token));
            if (i+1 < app.queue.size()) items.put("На позицию ниже", () ->
                app.command("move-queued","from",i,"to",i+1,"generation",token));
            items.put("Убрать из очереди", () ->
                app.command("remove-queued","positions",new JSONArray().put(i),"generation",token));
        }
        menu(item.optString("title"),items);
        return !items.isEmpty();
    }

    private void enqueue(String key, boolean next) {
        if (app.queue.isEmpty()) app.play("enqueue","key",key,"next",next);
        else app.command("enqueue","key",key,"next",next);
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
        top.addView(button("⋮","Навигация и обновление",this::navigation),dp(48),-1);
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
        list.setOnItemLongClickListener((parent,v,i,id) -> rowActions(false,i));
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
        queue.setOnItemLongClickListener((parent,v,i,id) -> rowActions(true,i));
        queue.setOnItemClickListener((parent,v,i,id) -> {
            app.play("select","index",i,"generation",app.queueGeneration);
            toggleQueue();
        });
        flex(full,queue);
        add(full,queueMenu = button("Действия с очередью","Действия с очередью",this::queueActions),48);
        flex(full,lyrics = new LyricsPanel(this,app));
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
        flex(options,lyricsButton = button("Текст","Текст песни",this::toggleLyrics));
        flex(options,button("↗","Поделиться треком",this::share));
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
                && !(inside(queue,e) && queue.canScrollVertically(-1))
                && !(inside(lyrics,e) && lyrics.scrolled()) ? 1 : 0;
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
        else if (lyrics.getVisibility()==View.VISIBLE) toggleLyrics();
        else if (full.getVisibility()==View.VISIBLE) open(false);
        else if (!"local".equals(app.page)) app.command("local");
        else super.onBackPressed();
    }
    static String time(double seconds) {
        return String.format(Locale.ROOT,"%d:%02d",(int)seconds/60,(int)seconds%60);
    }

    void render(boolean rows) {
        if (lyrics.getVisibility()==View.VISIBLE) lyrics.refresh();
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
        getSystemService(InputMethodManager.class).hideSoftInputFromWindow(search.getWindowToken(),0);
        Intent intent = new Intent(Intent.ACTION_OPEN_DOCUMENT).setType("*/*")
            .putExtra(Intent.EXTRA_MIME_TYPES,new String[]{"audio/*","text/plain","text/lrc",
                "application/lrc","application/x-lrc","application/octet-stream"})
            .addCategory(Intent.CATEGORY_OPENABLE).putExtra(Intent.EXTRA_ALLOW_MULTIPLE,true);
        startActivityForResult(intent,1);
    }

    private void navigation() {
        LinkedHashMap<String,Runnable> items = new LinkedHashMap<>();
        items.put("Громкость плеера",this::volume);
        items.put("Поиск по моим трекам",this::localSearch);
        items.put("История прослушивания", () -> app.command("history"));
        items.put("Обновить страницу", () -> app.command("refresh"));
        items.put("Назад по страницам", () -> app.command("back"));
        items.put("Вперёд по страницам", () -> app.command("forward"));
        items.put("Сканировать локальную музыку", () -> {
            app.command("scan-local");
            app.notice("Сканирование запрошено");
        });
        menu("Навигация",items);
    }

    private void volume() {
        SeekBar slider = new SeekBar(this);
        slider.setMax(100);
        slider.setProgress((int)app.volume);
        slider.setContentDescription("Громкость плеера");
        new android.app.AlertDialog.Builder(this).setTitle("Громкость плеера")
            .setView(slider).setPositiveButton("Применить",(d,w) ->
                app.command("volume","value",slider.getProgress()))
            .setNegativeButton("Отмена",null).show();
    }

    private void localSearch() {
        EditText query = new EditText(this);
        query.setSingleLine();
        query.setHint("Трек, исполнитель или альбом");
        query.setFilters(new android.text.InputFilter[]{new android.text.InputFilter.LengthFilter(128)});
        new android.app.AlertDialog.Builder(this).setTitle("Поиск по моим трекам")
            .setView(query).setPositiveButton("Найти",(d,w) ->
                app.command("local","query",query.getText().toString().trim()))
            .setNeutralButton("Все треки",(d,w) -> app.command("local"))
            .setNegativeButton("Отмена",null).show();
    }

    private void share() {
        JSONObject track = app.current;
        if (track == null || "local".equals(track.optString("source"))) {
            app.notice("Для локального файла нет ссылки YouTube Music");
            return;
        }
        String id = track.optString("id");
        if (!id.matches("[A-Za-z0-9_-]{11}")) {
            app.notice("Ссылка для этого трека недоступна");
            return;
        }
        Intent send = new Intent(Intent.ACTION_SEND).setType("text/plain")
            .putExtra(Intent.EXTRA_TEXT,"https://music.youtube.com/watch?v="+id);
        startActivity(Intent.createChooser(send,"Поделиться треком"));
    }
    @Override protected void onActivityResult(int request,int result,Intent data) {
        super.onActivityResult(request,result,data);
        if (request!=1 || result!=RESULT_OK || data==null) return;
        ArrayList<Uri> selected = new ArrayList<>();
        ClipData clips = data.getClipData();
        if (clips != null) {
            if (clips.getItemCount()>100) { app.notice("Выберите до 100 файлов"); return; }
            for (int i=0;i<clips.getItemCount();i++) selected.add(clips.getItemAt(i).getUri());
        } else if (data.getData()!=null) selected.add(data.getData());
        MusicImport.start(app,selected);
    }
}

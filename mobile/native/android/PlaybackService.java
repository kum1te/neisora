package local.kumite.vesper;

import android.app.*;
import android.content.*;
import android.graphics.Bitmap;
import android.media.*;
import android.media.session.*;
import android.os.*;
import java.util.Objects;

public final class PlaybackService extends Service {
    private static final String CHANNEL = "playback";
    private PlayerApp app;
    private MediaSession session;
    private AudioManager manager;
    private AudioFocusRequest focus;
    private boolean focused;
    private long lastGeneration = -1, lastDuration = -1, lastPosition = -1, lastTime;
    private int lastState = -1;
    private String lastTitle;
    private Bitmap lastCover, thumbnail;
    private final BroadcastReceiver unplug = new BroadcastReceiver() {
        public void onReceive(Context context, Intent intent) {
            if (AudioManager.ACTION_AUDIO_BECOMING_NOISY.equals(intent.getAction())) pause();
        }
    };
    private void pause() {
        // A dispatched load may not have published buffering yet.
        app.interruptPlayback();
        releaseFocus();
    }
    private void releaseFocus() {
        if (focused) manager.abandonAudioFocusRequest(focus);
        focused = false;
    }
    boolean requestFocus() {
        if (!focused) focused = manager.requestAudioFocus(focus) == AudioManager.AUDIOFOCUS_REQUEST_GRANTED;
        if (!focused) app.notice("Не удалось получить аудиофокус");
        return focused;
    }

    @Override public void onCreate() {
        super.onCreate();
        app = (PlayerApp)getApplication();
        manager = getSystemService(AudioManager.class);
        focus = new AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN)
            .setAudioAttributes(new AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_MEDIA)
                .setContentType(AudioAttributes.CONTENT_TYPE_MUSIC).build())
            .setWillPauseWhenDucked(true)
            .setOnAudioFocusChangeListener(change -> { if (change < 0 && focused) pause(); },app.main)
            .build();
        session = new MediaSession(this,"neisora");
        session.setCallback(new MediaSession.Callback() {
            @Override public void onPlay() { if (app.paused) app.play("toggle"); }
            @Override public void onPause() { pause(); }
            @Override public void onStop() { pause(); stopSelf(); }
            @Override public void onSkipToNext() { app.play("next"); }
            @Override public void onSkipToPrevious() { app.play("previous"); }
            @Override public void onSeekTo(long ms) { app.seek(ms/1000.0); }
        });
        session.setActive(true);
        getSystemService(NotificationManager.class).createNotificationChannel(
            new NotificationChannel(CHANNEL,"Музыка",NotificationManager.IMPORTANCE_LOW));
        IntentFilter filter = new IntentFilter(AudioManager.ACTION_AUDIO_BECOMING_NOISY);
        if (Build.VERSION.SDK_INT >= 33) registerReceiver(unplug,filter,RECEIVER_NOT_EXPORTED);
        else registerReceiver(unplug,filter);
        app.service = this;
        refresh();
    }
    @Override public int onStartCommand(Intent intent,int flags,int id) {
        if (intent != null) {
            String action = intent.getAction();
            if ("pause".equals(action)) pause();
            else if ("next".equals(action) || "previous".equals(action)) app.play(action);
            else if ("resume".equals(action) && app.paused) app.play("toggle");
            else app.flushPlayback();
        }
        return START_NOT_STICKY;
    }

    private PendingIntent action(String name) {
        return PendingIntent.getService(this,0,new Intent(this,PlaybackService.class).setAction(name),
            PendingIntent.FLAG_IMMUTABLE);
    }
    void refresh() {
        String title = app.current == null ? "neisora" : app.current.optString("title");
        String artist = app.current == null ? "" : app.current.optString("subtitle");
        long duration = (long)(app.duration*1000), position = (long)(app.position*1000);
        int state = app.buffering ? PlaybackState.STATE_BUFFERING :
            app.paused ? PlaybackState.STATE_PAUSED : PlaybackState.STATE_PLAYING;
        boolean changed = app.generation != lastGeneration || !Objects.equals(title,lastTitle) || lastCover != app.cover
            || duration != lastDuration;
        long now = SystemClock.elapsedRealtime();
        long expected = lastPosition + (state == PlaybackState.STATE_PLAYING ? now-lastTime : 0);
        if (!changed && state == lastState && Math.abs(position-expected)<350) return;
        session.setPlaybackState(new PlaybackState.Builder()
            .setActions(PlaybackState.ACTION_PLAY | PlaybackState.ACTION_PAUSE | PlaybackState.ACTION_PLAY_PAUSE |
                PlaybackState.ACTION_SKIP_TO_NEXT | PlaybackState.ACTION_SKIP_TO_PREVIOUS |
                PlaybackState.ACTION_SEEK_TO | PlaybackState.ACTION_STOP)
            .setState(state,position,state==PlaybackState.STATE_PLAYING?1:0,now).build());
        lastTime = now;
        lastPosition = position;
        if (!changed && state == lastState) return;
        if (state == PlaybackState.STATE_PAUSED && lastState == PlaybackState.STATE_PLAYING) releaseFocus();
        lastState = state;
        lastGeneration = app.generation;
        lastTitle = title;
        lastDuration = duration;
        if (lastCover != app.cover) {
            lastCover = app.cover;
            thumbnail = lastCover == null ? null : Bitmap.createScaledBitmap(lastCover,256,256,true);
        }
        session.setMetadata(new MediaMetadata.Builder()
            .putBitmap(MediaMetadata.METADATA_KEY_ALBUM_ART,thumbnail)
            .putString(MediaMetadata.METADATA_KEY_TITLE,title)
            .putString(MediaMetadata.METADATA_KEY_ARTIST,artist)
            .putLong(MediaMetadata.METADATA_KEY_DURATION,duration).build());
        PendingIntent open = PendingIntent.getActivity(this,0,new Intent(this,MainActivity.class),
            PendingIntent.FLAG_IMMUTABLE);
        boolean resume = app.paused && !app.buffering;
        Notification n = new Notification.Builder(this,CHANNEL)
            .setSmallIcon(android.R.drawable.ic_media_play).setContentTitle(title).setContentText(artist)
            .setContentIntent(open).setOnlyAlertOnce(true).setLargeIcon(thumbnail)
            .setStyle(new Notification.MediaStyle().setMediaSession(session.getSessionToken()).setShowActionsInCompactView(0,1,2))
            .addAction(android.R.drawable.ic_media_previous,"Назад",action("previous"))
            .addAction(resume ? android.R.drawable.ic_media_play : android.R.drawable.ic_media_pause,
                resume?"Играть":"Пауза",action(resume?"resume":"pause"))
            .addAction(android.R.drawable.ic_media_next,"Далее",action("next")).build();
        startForeground(1,n);
    }
    @Override public IBinder onBind(Intent intent) { return null; }
    @Override public void onDestroy() {
        app.service = null;
        app.interruptPlayback();
        unregisterReceiver(unplug);
        releaseFocus();
        session.release();
        super.onDestroy();
    }
}

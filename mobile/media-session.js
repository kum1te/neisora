// Only local playback registers system controls. Retired callbacks must be inert.
function bindMediaSession(source, title, active, play, skip) {
  const session = navigator.mediaSession
  const optional = action => {
    try { action() } catch { /* Individual controls vary by platform. */ }
  }
  function position() {
    if (!active() || !session?.setPositionState) return
    const duration = source.duration
    if (!Number.isFinite(duration) || duration <= 0) return
    optional(() => session.setPositionState({
      duration, position: Math.min(duration, source.currentTime), playbackRate: source.playbackRate
    }))
  }
  function update(playing) {
    if (!active() || !session) return
    optional(() => { session.playbackState = playing ? "playing" : "paused" })
    position()
  }
  function seek(target) {
    if (Number.isFinite(target) && Number.isFinite(source.duration)) {
      source.currentTime = Math.max(0, Math.min(source.duration, target))
    }
  }
  if (session) {
    optional(() => session.setPositionState())
    optional(() => { session.metadata = new MediaMetadata({ title, album: "neisora" }) })
    update(false)
    const actions = {
      play,
      pause: () => source.pause(),
      previoustrack: () => skip(-1),
      nexttrack: () => skip(1),
      seekto: event => seek(event.seekTime),
      seekbackward: event => seek(source.currentTime - (event.seekOffset ?? 10)),
      seekforward: event => seek(source.currentTime + (event.seekOffset ?? 10))
    }
    for (const [name, handler] of Object.entries(actions)) {
      optional(() => session.setActionHandler(name, event => {
        if (active()) handler(event)
      }))
    }
  }
  return { update, position }
}

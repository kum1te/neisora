const test = require("node:test")
const assert = require("node:assert/strict")
const vm = require("node:vm")
const fs = require("node:fs")

function adapter(mediaSession) {
  const code = fs.readFileSync(require.resolve("./media-session.js"), "utf8")
  return vm.runInNewContext(code + "\nbindMediaSession", {
    navigator: { mediaSession },
    MediaMetadata: class { constructor(data) { Object.assign(this, data) } }
  })
}

test("system playback, seek bounds and stale callbacks", () => {
  const actions = {}
  const session = {
    setActionHandler(name, fn) { actions[name] = fn },
    setPositionState(state) { this.state = state }
  }
  let active = true, playing = false, offset = 0
  const source = { duration: 40, currentTime: 0, playbackRate: 1, pause() { playing = false } }
  const controls = adapter(session)(source, "Fixture", () => active,
    () => { playing = true }, value => { offset += value })
  assert.equal(session.metadata.title, "Fixture")
  actions.play()
  controls.update(playing)
  assert.equal(session.playbackState, "playing")
  actions.seekto({ seekTime: 35.25 })
  controls.position()
  assert.equal(session.state.position, 35.25)
  actions.seekforward({})
  assert.equal(source.currentTime, 40)
  actions.seekbackward({ seekOffset: 80 })
  assert.equal(source.currentTime, 0)
  actions.pause()
  assert.equal(playing, false)
  actions.nexttrack()
  active = false
  actions.previoustrack()
  actions.play()
  actions.seekto({ seekTime: 23 })
  controls.update(false)
  assert.equal(session.playbackState, "playing")
  assert.equal(source.currentTime, 0)
  assert.equal(playing, false)
  assert.equal(offset, 1)
})

test("missing and partial Media Session implementations", () => {
  for (const session of [undefined, { setActionHandler() { throw Error("unsupported") } }]) {
    adapter(session)({}, "Fixture", () => true, () => {}, () => {}).update(true)
  }
})

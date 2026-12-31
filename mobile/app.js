const tracks = [
  ["После заката", "Линия моря", 218],
  ["Polar Echo", "Aster Vale", 192],
  ["Тёплый воздух", "Северный сад", 253],
  ["Glass Rivers", "Mira Fields", 167],
  ["На орбите", "Линия моря", 224],
  ["Daybreak", "Echo Lane", 201]
]
const $ = selector => document.querySelector(selector)
const dialog = $("dialog")
const search = $("input[type=search]")
const likes = new Set([1, 3])
const pages = ["Главная", "Поиск", "Медиатека"]
let page = 0, current = 0, playing = false, position = 0, queue = false

function element(tag, className = "", text = "") {
  const node = document.createElement(tag)
  node.className = className
  node.textContent = text
  return node
}

function control(icon, label, action) {
  const button = element("button")
  button.ariaLabel = label
  button.onclick = action
  if (icon) {
    const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg")
    const use = document.createElementNS(svg.namespaceURI, "use")
    use.setAttribute("href", "#" + icon)
    svg.append(use)
    button.append(svg)
  }
  return button
}

function art(i) {
  const cover = element("span", "art")
  cover.style.setProperty("--tone", i * 73 + "deg")
  cover.style.setProperty("--angle", (i % 2 ? -25 : 21) + "deg")
  return cover
}

function meta(i) {
  const box = element("span", "meta")
  box.append(element("b", "", tracks[i][0]), element("small", "", tracks[i][1]))
  return box
}

function time(seconds) {
  if (!Number.isFinite(seconds)) return "—:—"
  seconds = Math.floor(seconds)
  return Math.floor(seconds / 60) + ":" + String(seconds % 60).padStart(2, "0")
}

function select(i, open = true, autoplay = true) {
  current = (i + tracks.length) % tracks.length
  position = 0
  playing = autoplay
  if (files.length) loadAudio(autoplay)
  render()
  if (open) expand()
  else if (dialog.open) expand(queue)
}

function row(i, card = false, mini = false) {
  const button = control(null, tracks[i][0] + " · " + tracks[i][1], mini ? () => expand() : () => select(i))
  button.className = card ? "" : "row"
  button.append(art(i), meta(i))
  if (!card && !mini) {
    button.classList.toggle("active", i === current)
    button.append(element("small", "", time(tracks[i][2])))
  }
  return button
}

function results() {
  const query = search.value.trim().toLowerCase()
  const ids = tracks.map((_, i) => i).filter(i => {
    if (page === 2) return likes.has(i)
    return page === 0 || tracks[i].slice(0, 2).join(" ").toLowerCase().includes(query)
  })
  $("#results").replaceChildren(...ids.map(i => row(i)))
  if (!ids.length) $("#results").textContent = page === 2 ? "Нажмите сердечко в плеере, чтобы сохранить трек." : "Ничего не найдено"
}

function playButton() {
  return control(playing ? "pause-filled" : "play-filled", playing ? "Пауза" : "Играть", () => {
    if (audio) {
      if (audio.paused) startAudio(audio)
      else audio.pause()
      return
    }
    playing = !playing
    renderMini()
    if (dialog.open) expand()
  })
}

function renderMini() {
  updateTicker()
  $("#mini").replaceChildren(row(current, false, true), playButton(),
    control("next", "Следующий", () => select(current + 1, false, playing)))
}

function render() {
  $("h1").textContent = page === 0 ? "Для вас" : pages[page]
  search.hidden = page !== 1
  const featured = $("#featured")
  featured.replaceChildren()
  if (page === 0) {
    const cards = element("div", "cards")
    cards.append(...tracks.slice(0, 4).map((_, i) => row(i, true)))
    featured.append(cards, element("h2", "", "Все треки"))
  } else if (page === 2) featured.append(element("h2", "", "Любимые треки"))
  results()
  renderMini()
  $("nav").replaceChildren(...["home", "search", "library"].map((icon, i) => {
    const button = control(icon, pages[i], () => {
      page = i
      render()
      $("main").scrollTop = 0
      if (page === 1) search.focus()
    })
    button.append(pages[i])
    if (page === i) button.className = "active"
    return button
  }))
}

function expand(showQueue = false) {
  queue = showQueue
  $(".top").replaceChildren(control("arrow-down", "Свернуть", () => dialog.close()),
    queue ? "Очередь" : "Сейчас играет",
    control(queue ? "close" : "queue", queue ? "К плееру" : "Очередь", () => expand(!queue)))
  const details = $("#details")
  details.replaceChildren()
  dialog.scrollTop = 0
  if (!dialog.open) dialog.showModal()
  if (queue) {
    details.append(...tracks.map((_, i) => row((current + i) % tracks.length)))
    return
  }
  const info = element("div", "info")
  const like = control(likes.has(current) ? "heart-filled" : "heart", "Любимые треки", () => {
    if (!likes.delete(current)) likes.add(current)
    results()
    expand()
  })
  like.setAttribute("aria-pressed", likes.has(current))
  info.append(meta(current), like)
  const slider = element("input")
  slider.type = "range"
  slider.ariaLabel = "Позиция"
  slider.disabled = !tracks[current][2]
  slider.max = tracks[current][2] || 1
  slider.step = "0.01"
  slider.value = position
  const times = element("div", "times")
  const elapsed = element("span", "", time(position))
  times.append(elapsed, time(tracks[current][2]))
  slider.oninput = () => {
    position = slider.valueAsNumber
    if (audio) audio.currentTime = position
    elapsed.textContent = time(position)
  }
  const controls = element("div", "controls")
  controls.append(control("previous", "Предыдущий", () => select(current - 1)),
    playButton(), control("next", "Следующий", () => select(current + 1)))
  details.append(art(current), info, slider, times, controls)
}
search.oninput = results

let ticker
function updateTicker() {
  clearInterval(ticker)
  if (audio || !playing || document.hidden) return
  ticker = setInterval(() => {
    if (++position >= tracks[current][2]) {
      current = (current + 1) % tracks.length
      position = 0
      renderMini()
      results()
      if (dialog.open) expand(queue)
    } else if (dialog.open && !queue) {
      $("#details input").value = position
      $(".times span").textContent = time(position)
    }
  }, 1000)
}
document.addEventListener("visibilitychange", updateTicker)

const files = []
let audio = null
const statusLabel = $("header small")
const picker = control(null, "Добавить аудиофайлы", () => $("#files").click())
picker.textContent = "+"
$("header").append(picker)
$("#files").onchange = event => {
  const added = Array.from(event.target.files)
  if (!added.length) return
  const first = !files.length
  if (first) {
    tracks.length = 0
    likes.clear()
  }
  for (const file of added) {
    files.push(file)
    tracks.push([file.name.replace(/\.[^.]+$/, ""), "На устройстве", null])
  }
  event.target.value = ""
  page = 0
  if (first) select(0, false, false)
  else render()
}

function syncControls() {
  renderMini()
  if (dialog.open && !queue) $(".controls button:nth-child(2)").replaceWith(playButton())
}

function startAudio(source) {
  source.play().catch(() => {
    if (audio !== source || !source.paused) return
    playing = false
    statusLabel.textContent = "Не удалось запустить"
    syncControls()
  })
}

function loadAudio(autoplay) {
  const old = audio
  const source = audio = new Audio()
  const session = bindMediaSession(source, tracks[current][0], () => audio === source,
    () => startAudio(source), offset => select(current + offset, false))
  if (old) {
    old.pause()
    URL.revokeObjectURL(old.src)
    old.removeAttribute("src")
    old.load()
  }
  statusLabel.textContent = "На устройстве"
  playing = false
  source.onplaying = source.onpause = source.onerror = () => {
    if (audio !== source) return
    playing = !source.paused && !source.error
    session.update(playing)
    statusLabel.textContent = source.error ? "Ошибка аудио" : "На устройстве"
    syncControls()
  }
  source.ondurationchange = () => {
    if (audio !== source || !Number.isFinite(source.duration)) return
    tracks[current][2] = source.duration
    session.position()
    results()
    if (dialog.open && !queue) {
      const slider = $("#details input")
      slider.disabled = false
      slider.max = source.duration
      $(".times").lastChild.textContent = time(source.duration)
    }
  }
  source.onseeked = session.position
  source.ontimeupdate = () => {
    if (audio !== source) return
    position = source.currentTime
    if (dialog.open && !queue) {
      $("#details input").value = position
      $(".times span").textContent = time(position)
    }
  }
  source.onended = () => {
    if (audio === source && current + 1 < tracks.length) select(current + 1, false)
  }
  source.preload = "metadata"
  source.src = URL.createObjectURL(files[current])
  if (autoplay) startAudio(source)
}

render()

// Leave scrolling to the browser until a vertical pull starts at the top.
function bindSwipe(surface, direction, action) {
  let start
  surface.addEventListener("touchstart", event => {
    start = event.touches.length === 1 && surface.scrollTop <= 0 &&
      !event.target.closest("input") ? event.touches[0] : null
  }, { passive: true })
  surface.addEventListener("touchcancel", () => { start = null })
  function distance(point) {
    if (!start || !point || point.identifier !== start.identifier) return 0
    const dy = direction * (point.clientY - start.clientY)
    return dy > Math.abs(point.clientX - start.clientX) * 1.4 ? dy : 0
  }
  surface.addEventListener("touchmove", event => {
    if (!start) return
    const point = event.touches[0]
    if (event.touches.length !== 1 || surface.scrollTop > 0) {
      start = null
    } else if (distance(point) > 0) {
      if (event.cancelable) event.preventDefault()
    } else if (Math.hypot(point.clientX - start.clientX, point.clientY - start.clientY) > 10) {
      start = null
    }
  }, { passive: false })
  surface.addEventListener("touchend", event => {
    const trigger = distance(event.changedTouches[0]) >= 56
    start = null
    if (!trigger) return
    if (event.cancelable) event.preventDefault()
    action()
  }, { passive: false })
}
bindSwipe($("#mini"), -1, () => expand())
bindSwipe(dialog, 1, () => dialog.close())

"""Real settings persistence, classic rollback and responsive glass-panel geometry.

Run after regression.py in a disposable test profile, never a personal account.
"""
import time
from webdriver_client import execute, invoke, request, sid


def wait(script):
    deadline = time.monotonic() + 10
    while time.monotonic() < deadline:
        if execute(script):
            return
        time.sleep(.05)
    raise AssertionError(script)


def settings():
    execute("document.querySelector('.sidebar [aria-label=\"Настройки\"]').click()")
    wait("return !!document.querySelector('.interface-option')")


def select(style):
    execute("[...document.querySelectorAll('.interface-option')].find(b=>b.textContent.includes('" + style + "')).click()")


def geometry():
    return execute("return ['.app','.sidebar','.topbar','.content','.playerbar'].map(s=>{const c=getComputedStyle(document.querySelector(s));return [c.padding,c.margin,c.borderRadius,c.backdropFilter||c.webkitBackdropFilter]})")


original = invoke('get_appearance')['value']['preferences']
rect = request('/session/' + sid() + '/window/rect')
try:
    settings()
    select('Классический')
    wait("return document.documentElement.dataset.appearance==='classic'")
    classic = geometry()
    select('Матовое стекло')
    wait("return document.documentElement.dataset.appearance==='frosted'")
    wait("return document.querySelector('.interface-option.chosen').textContent.includes('Матовое стекло')")
    time.sleep(.2)
    saved = invoke('get_appearance')['value']['preferences']
    assert saved['interfaceStyle'] == 'frosted'
    assert saved['selected'] == original['selected'] and saved['custom'] == original['custom']
    invalid = {**saved, 'interfaceStyle': 'unknown'}
    assert not invoke('set_appearance', {'preferences': invalid})['ok']
    execute("document.querySelector('.sidebar [aria-label=\"Для тебя\"]').click()")
    settings()
    assert execute("return document.querySelector('.interface-option.chosen').textContent.includes('Матовое стекло')")
    select('Классический')
    wait("return document.documentElement.dataset.appearance==='classic'")
    assert geometry() == classic, 'classic shell must return without leftover glass geometry'
    select('Матовое стекло')
    wait("return document.documentElement.dataset.appearance==='frosted'")
    request('/session/' + sid() + '/window/rect', {'width': 1360, 'height': 900})
    time.sleep(.3)
    execute("document.querySelector('.appearance-panel').scrollIntoView({block:'start'})")
    execute("document.querySelector('.sidebar [aria-label=\"Для тебя\"]').click()")
    wait("return !!document.querySelector('.hero')")
    execute("if(!document.querySelector('.queue-panel'))document.querySelector('[aria-label=\"Очередь воспроизведения\"]').click()")
    for width in [1680, 1360, 1024, 760, 540, 420]:
        request('/session/' + sid() + '/window/rect', {'width': width, 'height': 900})
        wait('return innerWidth===' + str(width))
        time.sleep(.25)
        result = execute("""const r=s=>document.querySelector(s).getBoundingClientRect();
          const content=r('.content'),queue=r('.queue-panel'),bar=r('.playerbar'),sidebar=r('.sidebar');
          return {overflow:document.documentElement.scrollWidth>innerWidth,contentWidth:content.width,
          queueRight:queue.right,queueBottom:queue.bottom,barTop:bar.top,sidebarRight:sidebar.right,
          contentLeft:content.left,contentRight:content.right,queueLeft:queue.left};""")
        assert not result['overflow'] and result['contentWidth'] >= 240, (width, result)
        assert result['queueRight'] <= width and result['queueBottom'] < result['barTop'], (width, result)
        assert result['sidebarRight'] < result['contentLeft'], (width, result)
        if width > 1100:
            assert result['contentRight'] < result['queueLeft'], (width, result)
    print('Appearance: native preference, unchanged palettes, invalid style rejection, remount, exact classic rollback and 420–1680px panel layout PASS', flush=True)
finally:
    request('/session/' + sid() + '/window/rect', rect)
    # Keep the new style active for the subsequent playerbar/queue interaction tests.
    settings()
    select('Матовое стекло')
    execute("document.querySelector('.sidebar [aria-label=\"Для тебя\"]').click()")

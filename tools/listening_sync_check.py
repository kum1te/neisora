"""Account listening switch: real IPC persistence, event updates and narrow layout."""
import time
from webdriver_client import execute, invoke, request, sid

def wait(script):
    deadline=time.monotonic()+12
    while time.monotonic()<deadline:
        if execute(script):return
        time.sleep(.05)
    raise AssertionError(script)

def settings():
    execute("[...document.querySelectorAll('.sidebar button')].find(b=>b.textContent.trim()==='Настройки').click()")
    wait("return !!document.querySelector('.listening-sync [role=switch]')&&!document.querySelector('.listening-sync [role=switch]').disabled")

original=invoke('listening_sync')['value']['enabled']
window_rect=request('/session/'+sid()+'/window/rect')
try:
    settings()
    for desired in [False,True]:
        if invoke('listening_sync')['value']['enabled']!=desired:
            execute("document.querySelector('.listening-sync [role=switch]').click()")
        wait('return document.querySelector(".listening-sync [role=switch]").getAttribute("aria-checked")==='+repr(str(desired).lower()))
        assert invoke('listening_sync')['value']['enabled']==desired
        execute("document.querySelector('nav button').click()")
        settings()
        assert execute('return document.querySelector(".listening-sync [role=switch]").getAttribute("aria-checked")')==str(desired).lower()
    assert not invoke('set_listening_sync',{'enabled':'not-a-boolean'})['ok']
    assert invoke('listening_sync')['value']['enabled'] is True
    request('/session/'+sid()+'/window/rect', {'width':420,'height':800})
    wait("return window.innerWidth<=420")
    time.sleep(.35)
    assert execute("const b=document.querySelector('.listening-sync [role=switch]');const r=b.getBoundingClientRect();const p=document.querySelector('.listening-sync').getBoundingClientRect();return r.width>=40&&r.left>=p.left&&r.right<=p.right+1")
    request('/session/'+sid()+'/window/rect',window_rect)
    result=invoke('plugin:event|emit',{'event':'listening-sync','payload':{'enabled':False,'state':'waiting'}})
    assert result['ok']
    wait('return document.querySelector(".listening-sync [role=switch]").getAttribute("aria-checked")==="false"')
    assert invoke('listening_sync')['value']['enabled'] is True,'event does not write the native preference'
    print('Listening sync: real switch persistence/remount, invalid IPC rejection, native events and 420px layout PASS',flush=True)
finally:
    invoke('set_listening_sync',{'enabled':original})
    request('/session/'+sid()+'/window/rect',window_rect)
    execute("document.querySelector('nav button').click()")

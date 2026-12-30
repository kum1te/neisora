"""Check update preferences and presentation in a disposable, offline Qt session.

Uses synthetic release metadata for screenshots. No packages are installed.
"""
import argparse
import importlib.util
from pathlib import Path

FIXTURE=r"""
    property var updateFixture:({
        preferences:{automatic:true,notifications:true,previews:false},
        stage:"available",supported:true,show:true,error:"",downloaded:0,total:104857600,
        available:{version:"2.1.0",size:104857600,page:"https://github.com/kum1te/neisora/releases/tag/v2.1.0",
                   notes:"## neisora 2.1.0

Демонстрационное описание обновления для проверки интерфейса.

Сохранённая очередь будет доступна после перезапуска."}
    })
    function soundNamed(item,name) {
        if(item.objectName===name)return item
        for(const child of item.children) {const found=soundNamed(child,name);if(found)return found}
        return null
    }
    function soundCheck(ok,label){if(!ok){console.error("SOUND_FAILURE",label);Qt.quit()}}
    function soundShot(name){
        if(!backend.state.captureSoundDir)return
        updateDialog.item.contentItem.parent.grabToImage(i=>i.saveToFile(backend.state.captureSoundDir+"/"+name+".png"))
    }
    Timer {
        interval:250;running:true;repeat:true
        property int step:0
        property int ticks:0
        onTriggered:{
            if(++ticks>90){console.error("SOUND_FAILURE timeout",step);Qt.quit();return}
            const d=updateDialog.item
            switch(step){
            case 0:
                window.width=1200;window.height=850
                backend.command("settings")
                break
            case 1:
                if(!vm.updates)return
                soundCheck(vm.updates.stage==="idle","preview does not auto-check")
                backend.command("update-preferences",{automatic:false,notifications:false,previews:false})
                break
            case 2:
                if(vm.updates.preferences.notifications)return
                soundCheck(!vm.updates.preferences.automatic,"preferences saved")
                backend.command("update-dismiss",{operation:"later"})
                break
            case 3:
                if(!vm.updates.preferences.remind_after)return
                backend.command("update-check")
                break
            case 4:
                if(vm.updates.stage==="checking")return
                soundCheck(vm.updates.stage==="failed","offline check fails inline")
                soundCheck(!vm.updates.show && !vm.updates.available,"no stale update banner")
                window.showUpdates()
                break
            case 5:
                d.model=Qt.binding(()=>window.updateFixture)
                break
            case 6:
                soundCheck(soundNamed(d.contentItem,"updateInstall").visible,"install action visible")
                soundShot("update-available")
                break
            case 7:
                window.updateFixture=Object.assign({},window.updateFixture,{stage:"downloading",downloaded:41943040})
                break
            case 8:
                soundCheck(!soundNamed(d.contentItem,"updateInstall").enabled,"no duplicate install")
                soundShot("update-download")
                break
            case 9:
                window.updateFixture=Object.assign({},window.updateFixture,{stage:"available",error:"Не удалось подтвердить подпись обновления"})
                break
            case 10:
                soundShot("update-signature-error")
                break
            case 11:
                window.width=440;window.height=710
                backend.command("language",{code:"en"})
                break
            case 12:
                soundCheck(d.height<=window.height,"narrow dialog fits")
                soundShot("update-narrow")
                break
            case 13:
                window.updateFixture=Object.assign({},window.updateFixture,{supported:false,error:""})
                break
            case 14:
                soundCheck(!soundNamed(d.contentItem,"updateInstall").visible,"manual package cannot self-update")
                soundShot("update-manual")
                break
            case 15:
                window.updateFixture=Object.assign({},window.updateFixture,{supported:true,stage:"installing"})
                break
            case 16:
                soundCheck(!soundNamed(d.contentItem,"updateInstall").enabled,"install is not repeatable")
                d.close()
                window.updateFixture=Object.assign({},window.updateFixture,{stage:"available",error:""})
                window.vm=Qt.binding(()=>Object.assign({},backend.state,{updates:window.updateFixture}))
                break
            case 17:
                window.width=1200;window.height=850
                break
            case 18: {
                const banner=soundNamed(window.contentItem,"updateBanner")
                const settings=soundNamed(window.contentItem,"settingsNavigation")
                soundCheck(banner.visible && banner.y+banner.height<=settings.y,"banner fits above Settings")
                if(backend.state.captureSoundDir)banner.grabToImage(i=>i.saveToFile(backend.state.captureSoundDir+"/update-banner.png"))
                banner.forceActiveFocus()
                soundCheck(banner.activeFocus,"banner keyboard focus")
                banner.click()
                break
            }
            case 19:
                soundCheck(d.visible,"banner opens update details")
                d.close()
                window.width=440;window.height=710
                break
            case 20:
                soundCheck(soundNamed(window.contentItem,"updateBanner").visible,"compact update indicator")
                window.width=420;window.height=440
                window.showUpdates()
                break
            case 21:
                window.updateFixture=Object.assign({},window.updateFixture,{available:Object.assign({},window.updateFixture.available,{notes:"Длинное описание обновления. ".repeat(120)}),error:""})
                break
            case 22: {
                const install=soundNamed(d.contentItem,"updateInstall")
                const pos=install.mapToItem(window.contentItem,0,0)
                soundCheck(d.height<=window.height && pos.y>=0 && pos.y+install.height<=window.height,"long notes preserve visible primary action")
                soundShot("update-small")
                soundNamed(d.contentItem,"updateOptions").click()
                break
            }
            case 23:
                soundCheck(window.contextMenu && window.contextMenu.visible,"update options open")
                soundCheck(window.contextMenu.count===2,"skip and mute are available")
                if(backend.state.captureSoundDir)window.contextMenu.contentItem.grabToImage(i=>i.saveToFile(backend.state.captureSoundDir+"/update-options.png"))
                break
            case 24:
                window.contextMenu.close()
                d.close()
                console.log("SOUND_DONE")
                Qt.quit()
            }
            step++
        }
    }
}
"""

if __name__=="__main__":
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary",type=Path)
    parser.add_argument("--captures-dir",type=Path)
    args=parser.parse_args()
    specification=importlib.util.spec_from_file_location("sound_checks",Path(__file__).with_name("qt-sound-check.py"))
    module=importlib.util.module_from_spec(specification)
    specification.loader.exec_module(module)
    if args.captures_dir:args.captures_dir.mkdir(parents=True,exist_ok=True)
    module.run(args.binary.resolve(strict=True),
               args.captures_dir.resolve() if args.captures_dir else None, fixture=FIXTURE)

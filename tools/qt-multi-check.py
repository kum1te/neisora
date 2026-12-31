"""Isolated MultiListening UI checks. No external peers or media are contacted."""
import importlib.util
from pathlib import Path
s=importlib.util.spec_from_file_location("harness",Path(__file__).with_name("qt-sound-check.py"))
m=importlib.util.module_from_spec(s);s.loader.exec_module(m)
fixture=r"""
    property var multiFixture:({role:"idle",busy:false,error:"",members:[]})
    function soundNamed(item,name) {
        if(item.objectName===name)return item
        for(const child of item.children) {const found=soundNamed(child,name);if(found)return found}
        return null
    }
    function soundCheck(ok,label){if(!ok){console.error("SOUND_FAILURE",label);Qt.quit()}}
    function soundShot(name){
        if(!backend.state.captureSoundDir)return
        multiDialog.item.contentItem.parent.grabToImage(i=>i.saveToFile(backend.state.captureSoundDir+"/"+name+".png"))
    }
    Timer {
        interval:250;running:true;repeat:true
        property int step:0
        onTriggered:{
            const d=multiDialog.item
            switch(step) {
            case 0:window.width=1200;window.height=850;window.showMulti();backend.command("multi-join",{name:"Fixture",invitation:"invalid"});break
            case 1:
                if(!backend.state.multi?.error)return
                soundCheck(backend.state.multi.role==="idle" && !backend.state.multi.busy,"invalid invitation fails inline")
                soundCheck(!backend.state.multi.invite,"invalid invitation cannot create a room")
                d.model=Qt.binding(()=>window.multiFixture)
                break
            case 2:soundShot("multi-create");break

            case 3:soundCheck(!soundNamed(d.contentItem,"multiAllowRelays").checked,"relays disabled by default");soundNamed(d.contentItem,"multiJoinTab").click();break
            case 4:soundCheck(!soundNamed(d.contentItem,"multiStart").enabled,"invitation required");soundNamed(d.contentItem,"multiInvitation").text="neisora://listen/fixture";soundNamed(d.contentItem,"multiAllowRelays").click();soundCheck(soundNamed(d.contentItem,"multiAdvanced").visible,"relay options require permission");soundNamed(d.contentItem,"multiAdvanced").click();break
            case 5:soundShot("multi-join");break
            case 6:window.multiFixture={role:"host",busy:false,error:"",members:[{id:"1",name:"Кумите"},{id:"2",name:"Друг"}]};break
            case 7:soundShot("multi-host");soundCheck(soundNamed(d.contentItem,"multiCopy").visible,"copy invitation visible");break
            case 8:window.multiFixture={role:"guest",busy:false,error:"",connected:true,host:"Кумите",route:"direct",latency:32,members:[{id:"1",name:"Друг"}]};break
            case 9:soundShot("multi-guest");break
            case 10:window.width=440;window.height=710;backend.command("language",{code:"en"});break
            case 11:soundShot("multi-narrow");break
            case 12:window.multiFixture=Object.assign({},window.multiFixture,{connected:false,error:"Ведущий закрыл комнату."});break
            case 13:soundShot("multi-error");break
            case 14:window.width=420;window.height=440;break
            case 15:soundCheck(d.height<=window.height,"small dialog fits");soundShot("multi-small");break
            case 16:d.close();backend.command("multi-leave");break
            case 17:backend.command("diagnostics");break
            case 18:{
                if(!backend.state.diagnostics)return
                const report=JSON.parse(backend.state.diagnostics)
                soundCheck(report.schema===3,"detailed diagnostic schema")
                soundCheck(report.multiListening.role==="idle","left failed session")
                soundCheck(report.multiListening.lastFailure?.stage==="invitation","failure survives leaving the room")
                soundCheck(report.multiListening.events.some(e=>e.outcome==="failed"),"connection timeline exported")
                soundCheck(!backend.state.diagnostics.includes("neisora://listen/fixture"),"invitation content not exported")
                backend.command("clear-diagnostics")
                break
            }
            case 19:{
                const report=JSON.parse(backend.state.diagnostics || "{}")
                if(report.multiListening?.events?.length)return
                soundCheck(!report.multiListening.lastFailure,"explicit clear resets connection failures")
                console.log("SOUND_DONE");Qt.quit()
            }
            }
            step++
        }
    }
}
"""

if __name__=="__main__":
    import argparse
    parser=argparse.ArgumentParser(description="Check MultiListening presentation in an isolated offline session")
    parser.add_argument("binary",type=Path)
    parser.add_argument("--captures-dir",type=Path)
    args=parser.parse_args()
    if args.captures_dir:args.captures_dir.mkdir(parents=True,exist_ok=True)
    m.run(args.binary.resolve(strict=True),args.captures_dir.resolve() if args.captures_dir else None,fixture)

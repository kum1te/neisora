"""Exercise catalog presentation, ban search states and motion in an offline private profile.

Uses synthetic metadata, no provider audio and no real Google profile. Captures
show offscreen rendering; they are not a GPU frame-time benchmark.
"""
import argparse
import importlib.util
import shutil
import tempfile
from pathlib import Path

FIXTURE=r'''
    property bool fixtureRendering:true
    property int catalogEpoch:100000
    property bool motionReduced:false
    Binding {target:Theme;property:"reducedMotion";value:window.motionReduced}
    function soundNamed(item,name) {
        if(item.objectName===name)return item
        for(const child of item.children){const found=soundNamed(child,name);if(found)return found}
        return null
    }
    function soundCheck(ok,label){if(!ok){console.error("SOUND_FAILURE",label);Qt.quit()}}
    property int pendingCaptures:0
    property var captureCallbacks:({})
    Connections {
        target:backend
        function onFixtureCaptured(path,saved){
            soundCheck(saved,"capture saved "+path)
            pendingCaptures--
            const after=captureCallbacks[path];delete captureCallbacks[path]
            if(after)after()
        }
    }
    function soundShot(name,after){
        const directory=backend.state.captureSoundDir
        if(!directory){if(after)after();return}
        const path=directory+"/"+name+".png"
        captureCallbacks[path]=after
        pendingCaptures++
        backend.captureFixture(window,path)
    }
    function motionShot(prefix){frames.prefix=prefix;frames.frame=0;soundShot(prefix+"-0");frames.restart()}
    Timer {id:frames;interval:28;repeat:true;property string prefix:"";property int frame:0
        onTriggered:{soundShot(prefix+"-"+(++frame));console.log("CATALOG_FRAME",prefix,frame,queuePanel.reveal,Theme.motion);if(frame>=7)stop()}
    }
    function patch(data,generation){backend.presentFixture(JSON.stringify({type:"state",banGeneration:String(generation || ++catalogEpoch),state:data}))}
    property var trackFixture:({key:"fixture",id:"abcdefghijk",kind:"song",title:"Synthetic track",subtitle:"Synthetic Artist · Test album",artists:["Synthetic Artist"],artistLinks:[{id:"UCsynthetic",name:"Synthetic Artist"}],albumLink:{id:"MPREsynthetic",name:"Test album"},duration:"3:00",image:"",playable:true,opensPlayback:true})
    Timer {
        interval:250;running:true;repeat:true
        property int step:0
        property int ticks:0
        property bool narrowRevealed:false
        onTriggered:{
            if(++ticks>90){console.error("SOUND_FAILURE timeout",step);Qt.quit();return}
            if(pendingCaptures>0 || frames.running)return
            const settings=window.settingsPage
            switch(step){
            case 0:window.width=1200;window.height=850;backend.command("settings");break
            case 1:if(!settings || !vm.bans)return;break
            case 2:
                patch({banResults:[window.trackFixture,Object.assign({},window.trackFixture,{kind:"artist",id:"UCsynthetic",title:"Synthetic Artist",key:"artist-fixture"})],banSearchDone:true,banSearchLoading:false,bans:{enabled:true,entries:[{id:"artist:UCblocked",title:"Blocked artist",artist:"",channel:"UCblocked"},{id:"bbbbbbbbbbb",title:"Blocked track",artist:"synthetic"}]}})
                backend.revealFixture(window,"bansSection")
                break
            case 3:
                soundCheck(soundNamed(settings,"banSearchInput")!==null,"search belongs to settings")
                soundCheck(soundNamed(settings,"banSearchResults").count===2,"typed results visible")
                soundCheck(soundNamed(settings,"banSavedEntries").count===2,"saved entries visible")
                soundShot("banlist-wide",()=>patch({banResults:[],banSearchLoading:true,banSearchDone:false}))
                break
            case 4:
                patch({banResults:[window.trackFixture],banSearchLoading:false,banSearchDone:true},catalogEpoch-1)
                soundCheck(vm.banSearchLoading && vm.banResults.length===0,"late search event discarded")
                patch({banSearchLoading:false,banSearchDone:true,banSearchError:"Поиск не загрузился. Повтори запрос."})
                window.width=420;window.height=620;backend.revealFixture(window,"bansSection")
                break
            case 5:if(!narrowRevealed){backend.revealFixture(window,"bansSection");narrowRevealed=true;return}soundShot("banlist-narrow-error",()=>{window.width=1200;window.height=850;patch({page:"search",title:"Поиск: Synthetic",searchQuery:"Synthetic",searchFilter:"all",loading:false,feedError:false,sections:[{title:"Результаты",items:[window.trackFixture,Object.assign({},window.trackFixture,{kind:"artist",opensPlayback:false,key:"artist-fixture",id:"UCsynthetic",title:"Synthetic Artist"})]}]})});break
            case 6:
                soundCheck(soundNamed(feed,"searchFilter-albums")!==null,"album search filter")
                soundCheck(soundNamed(feed,"searchFilter-artists")!==null,"artist search filter")
                const title=soundNamed(feed,"trackTitle-fixture")
                soundCheck(title && title.text==="Synthetic track","track title navigation control")
                soundCheck(soundNamed(feed,"artistLink-0")!==null,"provider artist navigation control")
                soundShot("catalog-search",()=>{motionShot("queue-enter");window.queueOpen=true})
                break
            case 7:soundCheck(queuePanel.reveal>.99,"queue entered");soundShot("queue-open",()=>{motionShot("queue-exit");window.queueOpen=false});break
            case 8:soundCheck(!queuePanel.visible && !queueHost.active,"queue unloaded after exit");window.openEqualizer();break
            case 9:
                soundCheck(equalizer.item.opacity>.99,"dialog entered")
                soundShot("dialog-open",()=>{equalizer.close();window.queueOpen=true});break
            case 10:window.motionReduced=true;if(Theme.enterDuration!==0)return;window.queueOpen=false;motionShot("reduced-dialog");window.openEqualizer();break
            case 11:
                soundCheck(equalizer.item.opacity>.99,"reduced motion dialog usable")
                soundCheck(Theme.enterDuration===0,"reduced motion disables transitions")
                soundShot("dialog-reduced",()=>{equalizer.close();window.queueOpen=true});break
            case 12:soundCheck(queuePanel.reveal===1,"reduced queue reached terminal state");window.queueOpen=false;break
            case 13:soundCheck(!queueHost.active,"reduced queue released");window.motionReduced=false;window.queueOpen=true;reverseTimer.start();break
            case 14:if(queuePanel.visible)return;soundCheck(!queuePanel.visible,"rapid queue reversal settles closed");console.log("SOUND_DONE");Qt.quit()
            }
            step++
        }
    }
    Timer {id:reverseTimer;interval:60;onTriggered:window.queueOpen=false}
}
'''

if __name__ == "__main__":
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary",type=Path)
    parser.add_argument("--captures-dir",type=Path)
    args=parser.parse_args()
    spec=importlib.util.spec_from_file_location("sound_check",Path(__file__).with_name("qt-sound-check.py"))
    module=importlib.util.module_from_spec(spec);spec.loader.exec_module(module)
    if args.captures_dir:args.captures_dir.mkdir(parents=True,exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="neisora-qt-catalog-") as temporary:
        captures=Path(temporary) if args.captures_dir else None
        module.run(args.binary.resolve(strict=True),captures,FIXTURE)
        if args.captures_dir:
            for path in captures.glob("*.png"):shutil.copy2(path,args.captures_dir/path.name)

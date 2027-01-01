import Neisora 1.0
import QtQuick
import QtQuick.Controls
import QtQuick.Window
import QtQuick.Effects
Menu {
    id: control
    property bool queueStyle:false
    implicitWidth:queueStyle ? 220 : 260
    padding:7
    margins:8
    popupType:Popup.Item
    palette.windowText: Theme.text
    palette.text: Theme.text
    background: Item {
        Rectangle {
            anchors.fill:parent;radius:12;color:Theme.surface
            layer.enabled:control.visible
            layer.effect:MultiEffect {shadowEnabled:true;shadowColor:"black";shadowOpacity:control.queueStyle ? 8/15 : .6;shadowBlur:1;blurMax:control.queueStyle ? 30 : 48;shadowVerticalOffset:control.queueStyle ? 10 : 16}
        }
        Rectangle {anchors.fill:parent;radius:12;color:Theme.surface;border.width:1;border.color:Theme.line}
    }
    opacity:0
    enter:Transition {enabled:Theme.motion;NumberAnimation {property:"opacity";to:1;duration:Theme.feedbackDuration;onDurationChanged:if(duration===0 && running)complete();easing.type:Easing.OutCubic}}
    exit:Transition {enabled:Theme.motion;NumberAnimation {property:"opacity";to:0;duration:Theme.exitDuration;onDurationChanged:if(duration===0 && running)complete();easing.type:Easing.OutCubic}}
    delegate: UiMenuItem {}
    readonly property var shellWindow:parent ? parent.Window.window : null
    function openBelow(anchor,gap) {
        if(!shellWindow || !anchor)return
        const surface=shellWindow.contentItem
        const bottom=anchor.mapToItem(surface,0,anchor.height)
        const left=Math.max(8,Math.min(bottom.x+anchor.width-width,surface.width-width-8))
        const top=Math.max(8,Math.min(bottom.y+gap,surface.height-implicitHeight-8))
        popup(surface,Math.round(left),Math.round(top))
    }
    closePolicy:Popup.CloseOnPressOutside | Popup.CloseOnEscape
    onAboutToShow:{
        if(!Theme.motion)opacity=1
        if(shellWindow && "contextMenu" in shellWindow){
            if(shellWindow.contextMenu!==control)shellWindow.dismissContextMenus()
            shellWindow.contextMenu=control
        }
    }
    onClosed:{opacity=0;if(shellWindow && "contextMenu" in shellWindow && shellWindow.contextMenu===control)shellWindow.contextMenu=null}
}

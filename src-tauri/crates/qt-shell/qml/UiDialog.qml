import Neisora 1.0
import QtQuick
import QtQuick.Controls

Dialog {
    id:dialog
    property real maximumWidth:480
    property Item initialFocusItem:null
    readonly property real maximumContentHeight:Math.max(0,(parent ? parent.height : 0)-32-topPadding-bottomPadding)
    // CSS dialog padding is inside a one-pixel border. WebKit's native dialog
    // max-width also reserves 2em + 6px at the reference's 16px root size.
    anchors.centerIn:parent
    width:Math.min(maximumWidth,Math.max(0,(parent ? parent.width : 0)-38))
    padding:1
    clip:true
    modal:true
    opacity:0
    Overlay.modal:Rectangle {color:"#99000000";Behavior on opacity {enabled:Theme.motion;NumberAnimation {duration:Theme.feedbackDuration}}}
    background:Rectangle {radius:22;color:Theme.surface;border.width:1;border.color:Theme.line}
    enter:Transition {
        enabled:Theme.motion
        NumberAnimation {property:"opacity";to:1;duration:Theme.enterDuration;onDurationChanged:if(duration===0 && running)complete();easing.type:Easing.OutCubic}
    }
    exit:Transition {enabled:Theme.motion;NumberAnimation {property:"opacity";to:0;duration:Theme.exitDuration;onDurationChanged:if(duration===0 && running)complete();easing.type:Easing.OutCubic}}
    onAboutToShow:if(!Theme.motion)opacity=1
    onClosed:opacity=0
    onOpened:if(initialFocusItem && initialFocusItem.visible && initialFocusItem.enabled)initialFocusItem.forceActiveFocus(Qt.PopupFocusReason)
}

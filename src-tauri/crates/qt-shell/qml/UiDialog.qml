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
    Overlay.modal:Rectangle {color:"#99000000"}
    background:Rectangle {radius:22;color:Theme.surface;border.width:1;border.color:Theme.line}
    onOpened:if(initialFocusItem && initialFocusItem.visible && initialFocusItem.enabled)initialFocusItem.forceActiveFocus(Qt.PopupFocusReason)
}

import QtQuick
import QtQuick.Controls
import QtQuick.Window

Flickable {
    id:scroll
    readonly property real contentPadding:width<410 ? 20 : 26
    default property alias paddedData:paddedBody.data
    property Item body:Item {
        id:paddedBody
        parent:scroll.contentItem
        x:scroll.contentPadding;y:scroll.contentPadding
        width:scroll.availableContentWidth
        height:Math.max(0,scroll.contentHeight-scroll.contentPadding*2)
    }
    readonly property real availableContentWidth:Math.max(0,width-contentPadding*2-(contentHeight>height ? 6 : 0))
    clip:true;boundsBehavior:Flickable.StopAtBounds
    ScrollBar.vertical:UiScrollBar {}
    readonly property var ownerWindow:Window.window
    Connections {target:scroll.ownerWindow;function onActiveFocusItemChanged(){Qt.callLater(scroll.revealFocus)}}
    onHeightChanged:Qt.callLater(revealFocus)
    function revealFocus(){
        if(!visible || !ownerWindow)return
        const focused=ownerWindow.activeFocusItem
        if(!focused)return
        let ancestor=focused
        while(ancestor && ancestor!==contentItem)ancestor=ancestor.parent
        if(!ancestor)return
        const top=focused.mapToItem(contentItem,0,0).y
        const bottom=top+Math.min(focused.height,height-16)
        if(top<contentY+8)contentY=Math.max(0,top-8)
        else if(bottom>contentY+height-8)contentY=Math.min(Math.max(0,contentHeight-height),bottom-height+8)
    }
}

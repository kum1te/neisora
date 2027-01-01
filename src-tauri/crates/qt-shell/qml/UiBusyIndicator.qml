import Neisora 1.0
import QtQuick
import QtQuick.Controls
import QtQuick.Controls.impl

BusyIndicator {
    id:control
    implicitWidth:32;implicitHeight:32;padding:0
    palette.dark:Theme.accent
    readonly property bool painted:{
        for(let item=control;item;item=item.parent)
            if(!item.visible || item.opacity<=0)return false
        return true
    }
    contentItem:IconLabel {
        id:arc
        icon.source:"qrc:/icons/loader.svg"
        icon.width:control.availableWidth;icon.height:control.availableHeight
        icon.color:control.palette.dark
        display:AbstractButton.IconOnly;alignment:Qt.AlignCenter
        opacity:control.running ? 1 : 0
        RotationAnimator on rotation {
            from:0;to:360;duration:1000;loops:Animation.Infinite
            running:control.running && control.painted && Theme.motion
        }
    }
}

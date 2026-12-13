import Neisora 1.0
import QtQuick
import QtQuick.Controls
ScrollBar {
    id:bar
    active:true;policy:ScrollBar.AsNeeded;padding:0;minimumSize:.04
    implicitWidth:6;implicitHeight:5
    background:Item {}
    contentItem:Rectangle {implicitWidth:6;implicitHeight:5;radius:3;color:Qt.rgba(1,1,1,bar.pressed ? .3 : .125);opacity:bar.size<1 ? 1 : 0}
}

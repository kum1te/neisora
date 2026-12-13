import Neisora 1.0
import QtQuick
import QtQuick.Layouts
RowLayout {
    id:heading
    property var section:({})
    property int number:0
    property bool showNumber:true
    property bool mobile:false
    property string fallbackTitle:Theme.t("Треки")
    spacing:14
    Column {
        Layout.fillWidth:true;spacing:5
        T {text:heading.section.subtitle || "";visible:text.length>0;font.pixelSize:9;color:Theme.frosted ? Theme.muted : "#777181"}
        T {width:parent.width;text:Theme.t(heading.section.title) || heading.fallbackTitle;font.pixelSize:Theme.frosted ? (heading.mobile ? 18 : 20) : 19;font.weight:Theme.cssWeight(560);font.letterSpacing:-.4;wrapMode:Text.WordWrap;elide:Text.ElideNone}
    }
    T {visible:heading.showNumber;Layout.alignment:Qt.AlignBottom;text:String(heading.number+1).padStart(2,"0");font.pixelSize:10;color:Theme.frosted ? Theme.muted : "#3c3d46"}
}

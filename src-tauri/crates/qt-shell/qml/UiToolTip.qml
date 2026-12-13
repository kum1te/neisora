import Neisora 1.0
import QtQuick
import QtQuick.Controls
ToolTip {
    id:tip
    delay:700;timeout:5000;padding:10
    width:Math.min(360,measure.implicitWidth+20)
    contentItem:T {text:tip.text;font.pixelSize:12;wrapMode:Text.WordWrap;maximumLineCount:6}
    background:Rectangle {radius:8;color:Theme.surface;border.width:1;border.color:Theme.line}
    T {id:measure;text:tip.text;font.pixelSize:12;visible:false}
}

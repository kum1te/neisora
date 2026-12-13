import Neisora 1.0
import QtQuick
import QtQuick.Controls
Label {
    property real cssLineHeight:0
    lineHeightMode:cssLineHeight>0 ? Text.FixedHeight : Text.ProportionalHeight
    lineHeight:cssLineHeight>0 ? font.pixelSize*cssLineHeight : 1
    color: Theme.text
    font.family:Theme.fontFamily
    font.pixelSize: 13
    textFormat: Text.PlainText
    elide: Text.ElideRight
}

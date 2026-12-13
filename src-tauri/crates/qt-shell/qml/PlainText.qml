import Neisora 1.0
import QtQuick
TextEdit {
    id:control
    property real cssLineHeight:1.65
    textFormat:TextEdit.PlainText;readOnly:true;selectByMouse:true;wrapMode:TextEdit.Wrap
    color:Theme.text;selectionColor:Theme.accent;selectedTextColor:Theme.accentText
    font.family:Theme.fontFamily;font.pixelSize:27
    function formatLines(){backend.setLineHeight(textDocument,font.pixelSize*cssLineHeight)}
    onTextChanged:Qt.callLater(formatLines)
    onFontChanged:Qt.callLater(formatLines)
    onCssLineHeightChanged:Qt.callLater(formatLines)
    Component.onCompleted:formatLines()
}

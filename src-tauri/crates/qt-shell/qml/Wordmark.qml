import Neisora 1.0
import QtQuick
T {
    property bool compact:false
    // Fixed branding only; provider and editable text use PlainText.
    textFormat:Text.StyledText
    text:(compact ? "n" : "neisora")+"<font color='"+Theme.accent+"'>.</font>"
    font.pixelSize:25;font.weight:Theme.cssWeight(650);font.letterSpacing:-1.4
}

pragma Singleton
import QtQuick
import "English.js" as English
QtObject {
    readonly property bool english:backend.state.language==="en"
    // Only application-owned copy goes through the dictionary. Keep song
    // names, lyrics, account content and editable metadata verbatim.
    function t(source) {
        if(!english || !source || typeof source!=="string")return source
        if(source.startsWith("Поиск: "))return "Search – "+source.slice(7)
        return Object.prototype.hasOwnProperty.call(English.messages,source) ? English.messages[source] : source
    }
    property bool reducedMotion: false
    property bool windowExposed:true
    readonly property bool motion:!reducedMotion && windowExposed
    readonly property int feedbackDuration:motion ? 120 : 0
    readonly property int enterDuration:motion ? 190 : 0
    readonly property int exitDuration:motion ? 130 : 0
    readonly property string fontFamily:Qt.application.font.family
    readonly property var value: backend.state.theme || ({})
    readonly property color accent: value.accent || "#d5c6ff"
    readonly property color background: value.background || "#0c0d10"
    readonly property color surface: value.surface || "#141318"
    readonly property color text: value.text || "#f4f3f6"
    readonly property bool frosted:false
    readonly property color muted: mix(text,surface,frosted ? .63 : .48)
    readonly property color eyebrowColor:frosted ? muted : "#6b6c7a"
    readonly property color navLabelColor:frosted ? muted : "#5f626e"
    readonly property int songRowHeight:55
    readonly property int localRowHeight:58
    readonly property int trackRowGap:3
    readonly property int queueRowHeight:57
    readonly property int queueRowPitch:60
    readonly property color line: frosted ? Qt.alpha(accent,.17) : Qt.rgba(text.r,text.g,text.b,.07)
    readonly property color panel:frosted ? Qt.alpha(surface,.7) : surface
    readonly property color glassEdge:Qt.alpha(accent,.29)
    readonly property color accentText: .2126*accent.r+.7152*accent.g+.0722*accent.b>145/255 ? "#18151d" : "#ffffff"
    readonly property color ambient:Math.max(accent.r,accent.g,accent.b)-Math.min(accent.r,accent.g,accent.b)<12/255 ? accent : Qt.hsla(accent.hslHue,.72,.6,1)
    function mix(a,b,weight) {return Qt.rgba(a.r*weight+b.r*(1-weight),a.g*weight+b.g*(1-weight),a.b*weight+b.b*(1-weight),1)}
    function cssWeight(value){return fontFamily==="SF Pro Display" && value>500 ? Math.round(value/100)*100 : value}
}

import QtQuick

Item {
    id:credit
    required property var app
    required property var entry
    property bool linksEnabled:true
    property string fallbackText:entry.subtitle || ""
    property string suffix:""
    property int pixelSize:11
    property color textColor:Theme.muted
    readonly property var artists:entry.artistLinks || []
    implicitHeight:Math.max(fallback.implicitHeight,links.implicitHeight)
    clip:true
    TextLink {
        id:fallback;anchors.fill:parent;visible:!credit.artists.length
        readonly property string performer:(credit.entry.artists || [])[0] || ""
        enabled:credit.linksEnabled && !!performer && (credit.entry.kind==="song" || credit.entry.kind==="album")
        text:credit.fallbackText;font.pixelSize:credit.pixelSize;textColor:credit.textColor
        onClicked:{credit.app.closeExpanded();backend.command("search",{query:performer,filter:"artists"})}
    }
    Row {
        id:links
        spacing:0
        visible:credit.artists.length>0
        Repeater {
            model:credit.artists
            delegate:Row {
                required property var modelData
                required property int index
                T {visible:index>0;text:", ";font.pixelSize:credit.pixelSize;color:credit.textColor}
                TextLink {
                    objectName:"artistLink-"+index
                    text:modelData.name
                    width:Math.min(implicitWidth,credit.width)
                    font.pixelSize:credit.pixelSize;textColor:credit.textColor
                    enabled:credit.linksEnabled
                    onClicked:credit.app.openDetails(credit.entry,index)
                }
            }
        }
        T {visible:!!credit.entry.albumLink;text:" · ";font.pixelSize:credit.pixelSize;color:credit.textColor}
        TextLink {
            visible:!!credit.entry.albumLink
            text:credit.entry.albumLink?.name || ""
            width:Math.min(implicitWidth,credit.width)
            font.pixelSize:credit.pixelSize;textColor:credit.textColor
            enabled:credit.linksEnabled
            onClicked:credit.app.openDetails(credit.entry,undefined,true)
        }
        T {text:credit.suffix;visible:!!text;font.pixelSize:credit.pixelSize;color:credit.textColor}
    }
}

import Neisora 1.0
import QtQuick
import QtQuick.Controls.impl
import QtQuick.Effects
import QtQuick.Window
Rectangle {
    id: cover
    property string imageKey: ""
    property int pixelSize:192
    property bool cacheDecoded:true
    readonly property int sourcePixels:Math.min(1024,Math.ceil(pixelSize*(Screen.devicePixelRatio || 1)))
    property bool showPlaceholder:true
    property string placeholderGlyph:"music"
    property real placeholderSize:Math.min(35,width/2)
    property color placeholderColor:Qt.rgba(1,1,1,.3)
    property bool placeholderGradient:false
    readonly property bool imageReady:artwork.status===Image.Ready
    readonly property bool placeholderVisible:showPlaceholder && !imageReady
    property vector2d imagePosition:Qt.vector2d(.5,.5)
    property real imageZoom:1
    property bool shadowEnabled:false
    property real shadowStrength:.267
    property real shadowDistance:24
    property real shadowRadius:65
    layer.enabled:shadowEnabled && visible
    layer.effect:MultiEffect {shadowEnabled:true;shadowColor:"black";shadowOpacity:cover.shadowStrength;shadowBlur:Math.min(1,cover.shadowRadius/64);blurMax:64;shadowHorizontalOffset:0;shadowVerticalOffset:cover.shadowDistance}
    property real saturation:0
    property real outlineWidth:0
    property color outlineColor:"transparent"
    property string artworkUrl:""
    property bool retried:false
    function requestImage(){
        if(!visible || !imageKey.length)return
        const large=sourcePixels>256
        if(artwork.status===Image.Error || !backend.artworkReady(imageKey,large))
            backend.command("artwork",{image:imageKey,large:large})
    }
    onImageKeyChanged:{
        retried=false
        artworkUrl=backend.artworkUrl(imageKey)
        Qt.callLater(requestImage)
    }
    onVisibleChanged:if(visible)Qt.callLater(requestImage)
    onSourcePixelsChanged:Qt.callLater(requestImage)
    Connections {
        target:backend
        function onArtworkChanged(key,url){if(key===cover.imageKey)cover.artworkUrl=url}
    }
    color: "#1d1d25"
    radius: 8
    clip: true
    RoundedGradient {
        anchors.fill:parent;radius:cover.radius
        fromColor:"#2a2533";toColor:"#171620";angle:145
        visible:cover.placeholderVisible && cover.placeholderGradient
    }
    Image {
        id: artwork
        anchors.fill: parent
        asynchronous: true
        source: cover.artworkUrl
        onStatusChanged:{
            // An on-disk cache prune can outlive the in-memory URL.
            if(status!==Image.Error || cover.retried || !cover.artworkUrl)return
            cover.retried=true
            backend.forgetMissingArtwork(cover.imageKey,cover.artworkUrl)
            Qt.callLater(cover.requestImage)
        }
        sourceSize: Qt.size(cover.sourcePixels,cover.sourcePixels)
        fillMode: Image.PreserveAspectCrop
        cache: cover.cacheDecoded
        visible: false
    }
    ShaderEffect {
        anchors.fill:parent
        property var source:artwork
        property vector2d imageExtent:Qt.vector2d(width,height)
        property real radius:cover.radius
        property real saturation:cover.saturation
        property vector2d imagePosition:cover.imagePosition
        property real imageZoom:cover.imageZoom
        vertexShader:"qrc:/shaders/cover.vert.qsb"
        fragmentShader:"qrc:/shaders/cover.frag.qsb"
        visible:cover.imageReady
    }
    IconLabel {
        anchors.centerIn:parent
        width:cover.placeholderSize;height:width
        icon.source:"qrc:/icons/"+cover.placeholderGlyph+".svg"
        icon.width:width;icon.height:height;icon.color:cover.placeholderColor
        visible:cover.placeholderVisible
    }
    Rectangle {anchors.fill:parent;radius:cover.radius;color:"transparent";border.width:cover.outlineWidth;border.color:cover.outlineColor;visible:cover.outlineWidth>0}

}

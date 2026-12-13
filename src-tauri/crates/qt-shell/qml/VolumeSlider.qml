import Neisora 1.0
import QtQuick
import QtQuick.Controls
import QtQuick.Effects

MusicSlider {
    id: control
    objectName: "volumeSlider"
    Accessible.name: Theme.t("Громкость")
    Accessible.description: percent
    readonly property string percent: Math.round(value) + "%"
    readonly property bool adjusting: pressed || linger.running
    readonly property real thumbCenter: handle.x + handle.width / 2
    required property real rightSpace
    from: 0
    to: 100
    stepSize: 1
    snapMode: Slider.SnapAlways
    liveEdits: true
    showHandle: true
    barHeight: 4
    implicitHeight: 28
    onEdited: newValue => backend.command("volume-live", {value:newValue})
    onCommitted: newValue => {
        // Brief key presses and single clicks should leave a readable value.
        if (visible) linger.restart()
        backend.command("volume", {value:newValue})
    }
    onVisibleChanged: if (!visible) linger.stop()
    Timer { id: linger; interval: 600 }

    Rectangle {
        anchors.centerIn: control.handle
        width: control.adjusting ? 18 : 16
        height: width
        radius: width / 2
        color: "transparent"
        border.width: control.adjusting ? 3 : 2
        border.color: Theme.surface
        Rectangle {
            anchors.centerIn: parent
            width: 22; height: width; radius: width / 2
            color: "transparent"
            border.width: 2
            border.color: Qt.alpha(Theme.accent, .2)
            visible: control.adjusting
        }
    }

    ToolTip {
        id: bubble
        objectName: "volumePercent"
        visible: control.visible && control.adjusting
        popupType: Popup.Item
        closePolicy: Popup.NoAutoClose
        focus: false
        delay: 0
        timeout: -1
        text: control.percent
        horizontalPadding: 8
        verticalPadding: 6
        // Keep 100% inside a compact window. The pointer still tracks the thumb.
        x: Math.round(Math.min(control.thumbCenter - width / 2,
                               control.width + control.rightSpace - width - margins))
        y: -height - 6
        contentItem: T {
            text: bubble.text
            horizontalAlignment: Text.AlignHCenter
            font.pixelSize: 11
            font.features: {"tnum": 1}
        }
        background: Item {
            Rectangle {
                anchors.fill: parent
                radius: 6
                color: Theme.surface
                border.width: 1
                border.color: Theme.line
                layer.enabled: bubble.visible
                layer.effect: MultiEffect {
                    shadowEnabled: true
                    shadowColor: "black"
                    shadowOpacity: 4/15
                    shadowBlur: 1
                    blurMax: 12
                    shadowHorizontalOffset: 0
                    shadowVerticalOffset: 4
                }
            }
            Item {
                x: control.thumbCenter - bubble.x - width / 2
                y: parent.height - 1
                width: 10; height: 6
                clip: true
                Rectangle {
                    x: 2; y: -3
                    width: 6; height: 6; rotation: 45
                    color: Theme.surface
                    border.width: 1
                    border.color: Theme.line
                }
            }
        }
    }
}

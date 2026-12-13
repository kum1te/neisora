import Neisora 1.0
import QtQuick
import QtQuick.Effects
Item {
    id:backdrop
    property bool glass:false
    property real radius:17
    Rectangle {id:mask;width:backdrop.width;height:backdrop.height;radius:backdrop.radius;color:"white";visible:false;layer.enabled:true}
    Item {
        anchors.fill:parent
        layer.enabled:true
        layer.effect:MultiEffect {maskEnabled:true;maskSource:mask;maskThresholdMin:.5;maskSpreadAtMin:1;autoPaddingEnabled:false}
        RoundedGradient {anchors.fill:parent;radius:backdrop.radius;angle:backdrop.glass ? 125 : 115;fromColor:Theme.mix(Theme.accent,Theme.surface,backdrop.glass ? .18 : .13);toColor:backdrop.glass ? Qt.alpha(Theme.surface,.9) : Theme.surface}
        RadialGlow {anchors.fill:parent;visible:backdrop.glass;cx:.88;cy:.05;tint:Theme.accent;strength:.32}
        CircleStroke {anchors.fill:parent;visible:backdrop.glass;centerX:width-90;centerY:0;circleRadius:245;strokeWidth:90;strokeColor:Qt.alpha(Theme.accent,.03)}
        CircleStroke {anchors.fill:parent;visible:backdrop.glass;centerX:width-90;centerY:0;circleRadius:222.5;strokeWidth:45;strokeColor:Qt.alpha(Theme.accent,.04)}
        CircleStroke {anchors.fill:parent;visible:backdrop.glass;centerX:width-90;centerY:0;circleRadius:200;strokeWidth:1;strokeColor:Qt.alpha(Theme.accent,.22)}
    }
}

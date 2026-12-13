import Neisora 1.0
import QtQuick
Item {
    id:backdrop
    clip:true
    Repeater {model:[{x:.06,y:0,a:.38,stop:.48},{x:.93,y:.60,a:.24,stop:.48},{x:.45,y:1.10,a:.25,stop:.5}]
        RadialGlow {required property var modelData;width:backdrop.width;height:backdrop.height;cx:modelData.x;cy:modelData.y;strength:modelData.a;stop:modelData.stop;tint:Theme.ambient}
    }
}

import QtQuick
import QtQuick.Controls

ScrollView {
    id:control
    clip:true
    ScrollBar.horizontal.policy:ScrollBar.AlwaysOff
    // ScrollView's replacement bars need their own geometry; unlike Flickable,
    // its attached property does not position a custom ScrollBar automatically.
    ScrollBar.vertical:UiScrollBar {
        parent:control
        x:control.mirrored ? 0 : control.width-width
        y:control.topPadding
        height:control.availableHeight
    }
}

import Neisora 1.0
import QtQuick
import QtQuick.Controls
import QtQuick.Controls.impl
ComboBox {
    id:control
    property real cornerRadius:10
    property color panelColor:Theme.background
    implicitHeight:38
    leftPadding:12;rightPadding:34
    indicator:IconLabel {width:14;height:14;x:control.width-width-12;y:(control.height-height)/2;rotation:90;icon.source:"qrc:/icons/chevron-right.svg";icon.width:14;icon.height:14;icon.color:Theme.muted}
    contentItem:T {text:control.displayText;font:control.font;color:Theme.text;verticalAlignment:Text.AlignVCenter}
    font.family:Theme.fontFamily;font.pixelSize:12
    background:Rectangle {radius:control.cornerRadius;color:control.panelColor;border.width:1;border.color:control.activeFocus ? Theme.accent : Theme.line}
    delegate:ItemDelegate {
        id:option
        required property int index
        width:control.width-10;implicitHeight:40;padding:12
        highlighted:control.highlightedIndex===index
        contentItem:T {text:control.textAt(option.index);font:control.font;color:control.currentIndex===option.index ? Theme.accent : Theme.text;verticalAlignment:Text.AlignVCenter}
        background:Rectangle {radius:8;color:option.highlighted ? Qt.alpha(Theme.accent,.08) : "transparent"}
    }
    popup:Popup {
        opacity:0
        onAboutToShow:if(!Theme.motion)opacity=1
        onClosed:opacity=0
        enter:Transition {enabled:Theme.motion;NumberAnimation {property:"opacity";to:1;duration:Theme.feedbackDuration;onDurationChanged:if(duration===0 && running)complete()}}
        exit:Transition {enabled:Theme.motion;NumberAnimation {property:"opacity";to:0;duration:Theme.exitDuration;onDurationChanged:if(duration===0 && running)complete()}}
        y:control.height+8;width:control.width;padding:5
        implicitHeight:Math.min(300,options.contentHeight)+10
        background:Rectangle {radius:12;color:control.panelColor;border.width:1;border.color:Theme.line}
        contentItem:ListView {id:options;clip:true;implicitHeight:contentHeight;model:control.popup.visible ? control.delegateModel : null;currentIndex:control.highlightedIndex;highlightMoveDuration:0
            ScrollBar.vertical:UiScrollBar {width:5;policy:ScrollBar.AsNeeded}
        }
    }
}

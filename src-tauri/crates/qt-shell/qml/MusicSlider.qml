import Neisora 1.0
import QtQuick
import QtQuick.Controls
Slider {
    id: control
    property bool initialized: false
    property bool showHandle:false
    property int barHeight:3
    property real modelValue: 0
    property bool liveEdits: false
    property string editScope:""
    property string pressedScope:""
    property bool cancelled:false
    stepSize:.1
    property bool pending: false
    property real targetValue: 0
    property real editValue: 0
    signal committed(real newValue,string scope)
    signal edited(real newValue)
    function commit() {
        if(cancelled){resetDraft();return}
        preview.stop();targetValue=value;pending=true;settle.restart();committed(targetValue,pressed ? pressedScope : editScope)
    }
    function resetDraft(){preview.stop();settle.stop();pending=false;if(initialized)value=modelValue}
    onEditScopeChanged:{cancelled=pressed;if(!pressed)pressedScope=editScope;resetDraft()}
    onModelValueChanged: if(initialized && !pressed && (!pending || Math.abs(modelValue-targetValue)<1)) {pending=false;settle.stop();value=modelValue}
    onToChanged: if(initialized) {pending=false;settle.stop();if(!pressed)value=modelValue}
    onPressedChanged: {
        if(pressed){pressedScope=editScope;cancelled=false}
        else {if(cancelled || pressedScope!==editScope)resetDraft();else commit();cancelled=false}
    }
    onMoved: {if(cancelled)return;editValue=value;if(!pressed)commit();else if(liveEdits && !preview.running)preview.start()}
    Keys.onPressed:event=>{
        if(event.key===Qt.Key_Home)value=from
        else if(event.key===Qt.Key_End)value=to
        else if(orientation===Qt.Horizontal && (event.key===Qt.Key_Up || event.key===Qt.Key_Down)) {
            const increment=stepSize>0 ? stepSize : (to-from)/10
            value=Math.max(from,Math.min(to,value+(event.key===Qt.Key_Up ? increment : -increment)))
        }
        else if(event.key===Qt.Key_PageUp || event.key===Qt.Key_PageDown) {
            const increment=Math.max(stepSize,(to-from)/10)
            const requested=value+(event.key===Qt.Key_PageUp ? increment : -increment)
            const stepped=stepSize>0 ? from+Math.round((requested-from)/stepSize)*stepSize : requested
            value=Math.max(from,Math.min(to,stepped))
        }else return
        commit();event.accepted=true
    }
    Component.onCompleted: {value=modelValue;initialized=true}
    Timer {id:settle;interval:1500;onTriggered:{control.pending=false;control.value=control.modelValue}}
    Timer {id:preview;interval:50;onTriggered:control.edited(control.editValue)}
    hoverEnabled: true
    implicitHeight: 22
    padding: 0
    background: Rectangle {
        x: control.leftPadding
        y: control.topPadding + control.availableHeight / 2 - height / 2
        width: control.availableWidth
        height: control.barHeight
        radius: 2
        color: Qt.rgba(Theme.text.r,Theme.text.g,Theme.text.b,.13)
        Rectangle { width: control.visualPosition * parent.width; height: parent.height; radius: 2; color: Theme.accent }
    }
    handle: Rectangle {
        x: control.leftPadding + control.visualPosition * (control.availableWidth - width)
        y: control.topPadding + control.availableHeight / 2 - height / 2
        width: control.showHandle ? 12 : control.hovered || control.pressed || control.visualFocus ? 11 : 7
        height: width
        radius: width / 2
        color: Theme.accent
        visible: control.enabled && (control.showHandle || control.hovered || control.pressed || control.visualFocus)
    }
}

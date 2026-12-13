import Neisora 1.0
import QtQuick
import QtQuick.Controls
import QtQuick.Controls.impl
import QtQuick.Layouts

ColumnLayout {
    id:pane
    property var vm:backend.state
    readonly property var audio:vm.audio || ({devices:[],preferred:"auto",selected:"auto"})
    readonly property var devices:audio.devices || []
    readonly property bool busy:!!vm.audioBusy
    property bool opened:false
    property bool closeAfterSelection:false
    property bool selectionStarted:false
    readonly property string label:{
        for(let device of devices)if(device.name===audio.selected)return Theme.t(device.description)
        return busy && !devices.length ? Theme.t("Загружаем устройства…") : Theme.t("Как в системе")
    }
    spacing:0
    onVisibleChanged:if(!visible)opened=false
    Component.onCompleted:syncDevices()
    onAudioChanged:Qt.callLater(syncDevices)
    ListModel {id:deviceModel}
    function syncDevices(){
        // Keep focused rows alive when mpv reports the selected output again.
        const rows=(audio.fallback ? [{name:"",description:Theme.t("Сохранённое устройство · отключено"),unavailable:true}] : []).concat(devices)
        for(let i=0;i<rows.length;i++){
            const row={name:rows[i].name,description:rows[i].description,unavailable:!!rows[i].unavailable}
            let found=i
            while(found<deviceModel.count && deviceModel.get(found).name!==row.name)found++
            if(found===deviceModel.count)deviceModel.insert(i,row)
            else {if(found!==i)deviceModel.move(found,i,1);deviceModel.set(i,row)}
        }
        if(deviceModel.count>rows.length)deviceModel.remove(rows.length,deviceModel.count-rows.length)
    }
    Connections {target:backend;function onStateChanged(){
        if(pane.closeAfterSelection && pane.busy)pane.selectionStarted=true
        if(pane.closeAfterSelection && pane.selectionStarted && !pane.busy){
            pane.closeAfterSelection=false
            if(!Theme.t(pane.vm.audioError))pane.opened=false
        }
    }}
    function choose(name,close){
        if(busy)return
        closeAfterSelection=close
        selectionStarted=false
        backend.command("audio-output",{id:name})
    }
    function navigate(event,index){
        if(busy || ![Qt.Key_Up,Qt.Key_Down,Qt.Key_Home,Qt.Key_End].includes(event.key))return
        event.accepted=true
        const first=audio.fallback ? 1 : 0,count=options.count-first
        if(count<1)return
        const next=event.key===Qt.Key_Home ? first : event.key===Qt.Key_End ? options.count-1 : first+(index-first+(event.key===Qt.Key_Down ? 1 : -1)+count)%count
        options.positionViewAtIndex(next,ListView.Contain)
        Qt.callLater(function(){const item=options.itemAtIndex(next);if(item)item.forceActiveFocus(Qt.TabFocusReason)})
        choose(devices[next-first].name,false)
    }
    RowLayout {
        Layout.fillWidth:true;Layout.alignment:Qt.AlignTop;spacing:10
        ColumnLayout {
            Layout.fillWidth:true;Layout.preferredWidth:560;Layout.minimumWidth:0;Layout.maximumWidth:560;spacing:0
            Button {
                id:summary;objectName:"audioOutput"
                Layout.fillWidth:true;Layout.minimumWidth:0;implicitHeight:48.8;leftPadding:15;rightPadding:15
                hoverEnabled:true
                background:Rectangle {radius:12;color:Theme.background;border.width:1;border.color:summary.visualFocus ? Theme.accent : Theme.line}
                contentItem:RowLayout {spacing:14
                    T {Layout.fillWidth:true;text:pane.label;font.pixelSize:13}
                    IconLabel {width:17;height:17;icon.source:"qrc:/icons/chevron-right.svg";rotation:90;icon.width:17;icon.height:17;icon.color:Theme.text}
                }
                onClicked:pane.opened=!pane.opened
                Accessible.name:Theme.t("Выбрать аудиовыход: ")+pane.label
            }
            Pane {
                Layout.fillWidth:true;Layout.topMargin:8;Layout.preferredHeight:Math.min(300,options.contentHeight+12)
                visible:pane.opened;padding:6
                background:Rectangle {radius:12;color:Theme.background;border.width:1;border.color:Theme.line}
                contentItem:ListView {
                    id:options;clip:true;reuseItems:true
                    model:deviceModel
                    ScrollBar.vertical:UiScrollBar {}
                    delegate:ItemDelegate {
                        id:option
                        required property int index
                        required property var model
                        readonly property bool chosen:!!model.unavailable || pane.audio.preferred===model.name
                        width:options.width;implicitHeight:Math.max(43.2,copy.implicitHeight+24);padding:12
                        enabled:!pane.busy && !model.unavailable;opacity:enabled ? 1 : .35;hoverEnabled:true
                        background:Rectangle {radius:8;color:option.hovered ? Theme.surface : option.chosen ? Qt.alpha(Theme.accent,.08) : "transparent";border.width:option.visualFocus ? 1 : 0;border.color:Theme.accent}
                        contentItem:RowLayout {spacing:12
                            T {id:copy;Layout.fillWidth:true;text:Theme.t(option.model.description);font.pixelSize:12;wrapMode:Text.Wrap;elide:Text.ElideNone;color:option.chosen ? Theme.accent : Theme.text}
                            IconLabel {visible:option.chosen && !option.model.unavailable;width:16;height:16;icon.source:"qrc:/icons/check.svg";icon.width:16;icon.height:16;icon.color:Theme.accent}
                        }
                        onClicked:pane.choose(model.name,true)
                        Keys.onPressed:event=>pane.navigate(event,index)
                        Keys.onEscapePressed:{pane.opened=false;summary.forceActiveFocus(Qt.TabFocusReason)}
                        Accessible.role:Accessible.RadioButton
                        Accessible.name:Theme.t(model.description)
                        Accessible.checkable:true
                        Accessible.checked:chosen
                    }
                }
            }
        }
        IconButton {objectName:"refreshAudio";Layout.alignment:Qt.AlignTop;glyph:"refresh";text:Theme.t("Обновить аудиоустройства");busy:pane.busy;enabled:!pane.busy;onClicked:backend.command("audio-refresh")}
        Item {Layout.fillWidth:true;Layout.preferredWidth:0}
    }
    T {Layout.fillWidth:true;Layout.topMargin:12;wrapMode:Text.WordWrap;elide:Text.ElideNone;text:Theme.t(pane.vm.audioError) || "";visible:text.length>0;font.pixelSize:12;cssLineHeight:1.7;color:"#ffaaaa"}
    T {Layout.fillWidth:true;Layout.topMargin:14;wrapMode:Text.WordWrap;elide:Text.ElideNone;text:pane.audio.fallback ? Theme.t("Выбранное устройство отключено. Пока используем системный выход; вернёмся к выбранному при подключении.") : Theme.t("«Как в системе» следует системным настройкам звука. Выбор другого устройства действует только в neisora.");font.pixelSize:12;cssLineHeight:1.8;color:Theme.muted}
    T {Layout.fillWidth:true;Layout.topMargin:14;wrapMode:Text.WordWrap;elide:Text.ElideNone;text:Theme.t("Плеер работает без звука. Проверь подключение устройства или выбери другой выход.");visible:!!pane.audio.silent;font.pixelSize:12;cssLineHeight:1.8;color:Theme.muted}
}

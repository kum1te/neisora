import Neisora 1.0
import QtQuick
import QtQuick.Controls
import QtQuick.Controls.impl
import QtQuick.Layouts
Item {
    id:pane
    objectName:"queueController"
    required property var app
    component QueueMenuItem:UiMenuItem {font.pixelSize:11;leftPadding:11;rightPadding:11;textColor:Theme.muted}
    readonly property var vm:app.vm
    readonly property var entryFocusTarget:vm.queueCount ? queueSearch : closeQueue
    property bool selecting:false
    property var selected:[]
    property string selectionGeneration:""
    property int dragFrom:-1
    property int dragTo:-1
    property string dragGeneration:""
    property real pointerY:0
    function cancelDrag(){dragFrom=-1;dragTo=-1}
    function choose(position) {if(position===vm.queueIndex)return;selected=selected.includes(position) ? selected.filter(n=>n!==position) : selected.length<2000 ? selected.concat([position]) : selected;selectionGeneration=vm.queueGeneration}
    function beginDrag(entry,item,point){if(entry.index<=vm.queueIndex)return;dragFrom=entry.index;dragGeneration=entry.generation;updateDrag(item,point)}
    function updateDrag(item,point){pointerY=item.mapToItem(queueList,point).y;updateTarget()}
    function updateTarget(){const index=Math.max(0,Math.min(backend.queue.count-1,Math.floor((queueList.contentY+Math.max(0,Math.min(queueList.height-1,pointerY)))/Theme.queueRowPitch)));const entry=backend.queue.get(index);dragTo=entry.index>vm.queueIndex ? entry.index : -1}
    function finishDrag(){const from=dragFrom,to=dragTo,generation=dragGeneration;cancelDrag();if(to>=0 && to!==from)backend.command("move-queued",{from:from,to:to,generation:generation})}
    function navigate(event,at){let wanted=at;const page=Math.max(1,Math.floor(queueList.height/Theme.queueRowPitch));if(event.key===Qt.Key_Up)wanted--;else if(event.key===Qt.Key_Down)wanted++;else if(event.key===Qt.Key_PageUp)wanted-=page;else if(event.key===Qt.Key_PageDown)wanted+=page;else if(event.key===Qt.Key_Home)wanted=0;else if(event.key===Qt.Key_End)wanted=backend.queue.count-1;else return;event.accepted=true;wanted=Math.max(0,Math.min(backend.queue.count-1,wanted));queueList.positionViewAtIndex(wanted,ListView.Contain);Qt.callLater(function(){const item=queueList.itemAtIndex(wanted);if(item)item.forceActiveFocus()})}
    Connections {target:backend
        function onStateChanged(){if(pane.selectionGeneration!==(pane.vm.queueGeneration || "0")){pane.selected=[];pane.selectionGeneration=pane.vm.queueGeneration || "0"}pane.selected=pane.selected.filter(n=>n!==pane.vm.queueIndex);if(pane.dragFrom>=0 && pane.dragGeneration!==pane.vm.queueGeneration)pane.cancelDrag()}
    }
    function revealSelection(){queueList.revealCurrent()}
    Component.onDestruction:if(queueSearch && queueSearch.text.length)backend.filterQueue("")
    onVisibleChanged:if(!visible)cancelDrag()
    Connections {target:pane.app;function onQueueOpenChanged(){
        if(!pane.app.queueOpen){pane.selecting=false;pane.selected=[];queueSearch.clear()}
        else Qt.callLater(queueList.revealCurrent)
    }}
    Timer {interval:16;repeat:true;running:pane.visible && pane.dragFrom>=0
        onTriggered:{const edge=48;let step=pane.pointerY<edge ? -(edge-pane.pointerY)*.3 : pane.pointerY>queueList.height-edge ? (pane.pointerY-(queueList.height-edge))*.3 : 0;if(step){queueList.contentY=Math.max(0,Math.min(queueList.contentHeight-queueList.height,queueList.contentY+Math.max(-24,Math.min(24,step))));pane.updateTarget()}}
    }
    ColumnLayout {
        anchors.fill:parent;anchors.leftMargin:app.frosted ? 18 : 22;anchors.rightMargin:app.frosted ? 18 : 21;anchors.topMargin:app.frosted ? 24 : 28;anchors.bottomMargin:app.frosted ? 17 : 28;spacing:0
        RowLayout {Layout.fillWidth:true;Layout.fillHeight:false
            Column {Layout.fillWidth:true;spacing:10
                T {text:Theme.t("СЛЕДОМ ЗА ТОБОЙ");font.pixelSize:9;font.letterSpacing:2.1;color:Theme.eyebrowColor}
                T {text:Theme.t("Очередь");font.pixelSize:app.frosted ? 24 : 23;font.weight:Theme.cssWeight(550);font.letterSpacing:-.5}
            }
            IconButton {id:closeQueue;glyph:"close";iconSize:19;text:Theme.t("Закрыть очередь");onClicked:pane.app.queueOpen=false}
        }
        T {Layout.fillWidth:true;Layout.topMargin:app.frosted ? 13 : 16;Layout.bottomMargin:app.frosted ? 17 : 21;visible:!!vm.queueCount;text:(vm.queueTitle || "YouTube Music")+(vm.dynamic ? Theme.t(" · живая подборка") : "");font.pixelSize:10;cssLineHeight:1.6;color:Theme.muted;wrapMode:Text.WordWrap;elide:Text.ElideNone}
        UiTextField {id:queueSearch;objectName:"queueSearch";Layout.fillWidth:true;Layout.bottomMargin:14;visible:!!vm.queueCount;implicitHeight:35;font.pixelSize:11;placeholderText:Theme.t("Найти в очереди");leftPadding:36;rightPadding:text.length ? 38 : 12;onTextChanged:backend.filterQueue(text)
            background:Rectangle {radius:app.frosted ? 18 : 10;color:app.frosted ? Qt.alpha(Theme.background,.25) : "transparent";border.width:1;border.color:queueSearch.activeFocus ? Theme.accent : app.frosted ? Theme.glassEdge : Theme.line}
            IconLabel {x:12;anchors.verticalCenter:parent.verticalCenter;width:15;height:15;icon.source:"qrc:/icons/search.svg";icon.width:15;icon.height:15;icon.color:Theme.muted}
            IconButton {anchors.right:parent.right;anchors.rightMargin:12;anchors.verticalCenter:parent.verticalCenter;implicitWidth:18;implicitHeight:18;iconSize:13;glyph:"close";text:Theme.t("Очистить поиск");visible:queueSearch.text.length>0;onClicked:queueSearch.clear()}
        }
        RowLayout {Layout.fillWidth:true;Layout.fillHeight:false;Layout.minimumHeight:32;spacing:8;visible:!!vm.queueCount
            T {text:pane.selecting ? pane.selected.length+Theme.t(" выбрано") : queueSearch.text ? Theme.t("Найдено ")+backend.queue.count+Theme.t(" из ")+(vm.queueCount || 0) : (vm.queueCount || 0)+Theme.t(" треков");font.pixelSize:11;color:Theme.muted;Layout.fillWidth:true}
            Button {id:undo;objectName:"queueUndo";visible:!pane.selecting && !!vm.canUndoQueue;text:Theme.t("Отменить");font.family:Theme.fontFamily;font.pixelSize:11;padding:2;leftPadding:6;rightPadding:6
                contentItem:IconLabel {text:undo.text;font:undo.font;spacing:5;icon.source:"qrc:/icons/undo.svg";icon.width:15;icon.height:15;icon.color:Theme.accent;color:Theme.accent}
                background:Item {}
                Rectangle {anchors.fill:parent;anchors.margins:-6;color:"transparent";border.width:2;border.color:Theme.accent;visible:undo.visualFocus}
                onClicked:backend.command("undo-queue")
            }
            IconButton {visible:pane.selecting;implicitWidth:27;implicitHeight:27;iconSize:17;glyph:"trash";text:Theme.t("Удалить выбранные треки");enabled:pane.selected.length>0;onClicked:{backend.command("remove-queued",{positions:pane.selected,generation:pane.selectionGeneration});pane.selected=[];pane.selecting=false}}
            IconButton {visible:pane.selecting;implicitWidth:27;implicitHeight:27;iconSize:17;glyph:"close";text:Theme.t("Отменить выбор");onClicked:{pane.selected=[];pane.selecting=false}}
            IconButton {id:queueActions;objectName:"queueActions";implicitWidth:28;implicitHeight:28;iconSize:19;visible:!pane.selecting;glyph:"more";text:Theme.t("Действия с очередью");onClicked:queueMenu.openBelow(queueActions,2)}
            UiMenu {id:queueMenu;queueStyle:true
                QueueMenuItem {icon.source:"qrc:/icons/list-plus.svg";text:Theme.t("Сохранить как плейлист");enabled:!!vm.queueCount;onTriggered:{if(vm.authenticated)pane.app.saveQueuePlaylist();else backend.command("settings")}}
                QueueMenuItem {icon.source:"qrc:/icons/moon.svg";text:Theme.t("Таймер сна");onTriggered:pane.app.showSleepTimer()}
                QueueMenuItem {icon.source:"qrc:/icons/check-square.svg";text:Theme.t("Выбрать треки");enabled:!!vm.queueCount;onTriggered:pane.selecting=true}
                QueueMenuItem {icon.source:"qrc:/icons/trash.svg";text:Theme.t("Очистить следующие");enabled:(vm.queueCount || 0)>vm.queueIndex+1 || !!vm.queueHasMore;onTriggered:backend.command("clear-following",{generation:vm.queueGeneration})}
            }
        }
        ListView {
            id:queueList
            onContentYChanged:pane.app.dismissContextMenus()
            objectName:"queueList"
            Layout.fillWidth:true;Layout.fillHeight:true;Layout.topMargin:vm.queueCount ? 9 : 0
            model:backend.queue;clip:true;reuseItems:true;cacheBuffer:Theme.queueRowPitch*3;spacing:Theme.queueRowPitch-Theme.queueRowHeight
            readonly property int scrollGutter:contentHeight>height ? 6 : 0
            currentIndex:backend.queue.selectedIndex
            property bool pendingCurrentReveal:false
            function revealCurrent(){if(visible && !moving && pane.dragFrom<0 && currentIndex>=0)positionViewAtIndex(currentIndex,ListView.Contain)}
            onCurrentIndexChanged:{if(visible)Qt.callLater(revealCurrent);else pendingCurrentReveal=true}
            onVisibleChanged:if(visible && pendingCurrentReveal){pendingCurrentReveal=false;Qt.callLater(revealCurrent)}
            ScrollBar.vertical:UiScrollBar {width:6;policy:ScrollBar.AsNeeded}
            delegate:TrackRow {
                required property var track
                required property int index
                width:queueList.width-queueList.scrollGutter;app:pane.app;entry:track;queued:true;queueController:pane
                selecting:pane.selecting;chosen:pane.selected.includes(track.index)
                dropTarget:pane.dragTo===track.index && pane.dragFrom!==track.index
                dragging:pane.dragFrom===track.index
                onSelectionToggled:pane.choose(track.index)
                Keys.onPressed:event=>pane.navigate(event,index)
            }
            footer:Item {width:queueList.width;height:3+(more.visible ? more.implicitHeight+18 : 0)
                UiButton {id:more;objectName:"moreQueueButton";y:21;visible:!!vm.queueHasMore;text:vm.queueMoreLoading ? Theme.t("Загружаем…") : Theme.t("Продолжить очередь");enabled:!vm.queueMoreLoading;onClicked:backend.command("more-queue",{generation:vm.queueGeneration})}
            }
            T {y:20;width:parent.width;wrapMode:Text.WordWrap;text:Theme.t("В очереди ничего не нашлось");color:Theme.muted;font.pixelSize:12;visible:!!vm.queueCount && backend.queue.count===0}
            Column {anchors.centerIn:parent;width:parent.width;spacing:18;visible:!vm.queueCount
                IconLabel {anchors.horizontalCenter:parent.horizontalCenter;width:34;height:34;icon.source:"qrc:/icons/queue.svg";icon.width:34;icon.height:34;icon.color:"#5f586c"}
                T {width:parent.width;text:Theme.t("Включи трек или микс.\nДальше музыка подхватит.");font.pixelSize:11;cssLineHeight:1.9;color:"#5f586c";horizontalAlignment:Text.AlignHCenter;wrapMode:Text.WordWrap;elide:Text.ElideNone}
            }
        }
    }
}

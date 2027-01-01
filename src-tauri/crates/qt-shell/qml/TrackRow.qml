import Neisora 1.0
import QtQuick
import QtQuick.Controls
import QtQuick.Controls.impl
import QtQuick.Layouts

ItemDelegate {
    id:row
    objectName:"trackRow-"+entry.key
    required property var app
    required property var entry
    property bool queued:false
    readonly property bool browseResult:!queued && app.page==="search" && !entry.opensPlayback && !!entry.key
    readonly property bool isLocal:entry.source==="local"
    property bool playing:queued ? !!entry.selected : !!app.current.id && app.current.id===entry.id
    property var queueController:null
    property bool selecting:false
    property bool chosen:false
    property bool dropTarget:false
    property bool dragging:false
    signal selectionToggled()
    property bool editablePlaylist:!queued && app.page==="collection" && !!app.vm.collection && !!app.vm.collection.editable && !!entry.setVideoId
    property bool playlistCanMoveUp:false
    property bool playlistCanMoveDown:false
    readonly property real extraWidth:queued ? 0 : (isLocal ? 63 : 32)+(app.compact ? 0 : 8)
    readonly property real selectionInset:queued && selecting && !entry.selected ? 30 : 0
    readonly property bool bodyHovered:hovered && bodyPointer.point.position.x<width-extraWidth
    readonly property string descriptionText:queued ? (isLocal ? Theme.t("На устройстве · ") : "")+(entry.subtitle || "")+(entry.manual ? Theme.t(" · Добавлено тобой") : "") : isLocal ? (entry.available===false ? Theme.t("Файл недоступен · ") : "")+(entry.subtitle || Theme.t("Без тегов")) : entry.subtitle || ""
    property var menu:null
    onEntryChanged:if(menu)menu.close()
    function actions(){
        if(!menu)menu=menuComponent.createObject(row)
        return menu
    }
    width:parent ? parent.width : 300
    height:queued ? Theme.queueRowHeight : isLocal ? Theme.localRowHeight : Theme.songRowHeight
    enabled:queued || entry.available!==false
    opacity:dragging ? .45 : !queued && entry.available===false ? .5 : 1
    hoverEnabled:true
    padding:8
    leftPadding:selectionInset+(queued ? 8 : app.compact ? 4 : 12)
    rightPadding:queued ? (entry.selected ? 8 : 62) : extraWidth+(app.compact ? 4 : 12)
    HoverHandler {id:bodyPointer}
    background:Rectangle {
        x:row.selectionInset;width:row.width-row.extraWidth-row.selectionInset;height:row.height
        radius:row.queued ? 8 : 9
        color:row.playing ? Qt.alpha(Theme.accent,Theme.frosted ? .16 : .05) : row.dropTarget ? Qt.alpha(Theme.accent,.07) : row.bodyHovered ? Theme.frosted && !row.queued ? Qt.alpha(Theme.accent,.08) : row.queued ? "#06ffffff" : "#05ffffff" : "transparent"
        Behavior on color {enabled:Theme.motion && row.visible;ColorAnimation {duration:Theme.feedbackDuration;onDurationChanged:if(duration===0 && running)complete()}}
        Rectangle {x:0;y:8;width:2;height:parent.height-16;color:Theme.accent;visible:row.queued && row.playing && Theme.frosted}
    }
    Rectangle {width:parent.width;height:2;color:Theme.accent;visible:row.dropTarget}
    Rectangle {x:row.selectionInset-6;y:-6;width:row.width-row.extraWidth-row.selectionInset+12;height:row.height+12;radius:15;color:"transparent";border.width:2;border.color:Theme.accent;visible:row.visualFocus}
    CheckBox {
        objectName:"queueSelect"+row.entry.index;visible:row.selectionInset>0;checked:row.chosen;padding:0;x:4;anchors.verticalCenter:parent.verticalCenter;implicitWidth:17
        indicator:Rectangle {width:17;height:17;radius:4;border.width:1;border.color:row.chosen ? Theme.accent : Theme.muted;color:row.chosen ? Theme.accent : "transparent"
            IconLabel {anchors.centerIn:parent;width:12;height:12;icon.source:"qrc:/icons/check.svg";icon.width:12;icon.height:12;icon.color:Theme.accentText;visible:row.chosen}
        }
        onClicked:row.selectionToggled()
        Accessible.name:Theme.t("Выбрать: ")+(row.entry.title || Theme.t("трек"))
    }
    contentItem:RowLayout {
        spacing:row.queued ? 10 : app.compact ? 8 : 13
        opacity:row.enabled ? 1 : .35
        T {visible:!row.queued && !!row.entry.rowNumber && !app.compact;Layout.preferredWidth:21;text:row.playing ? "♪" : row.entry.rowNumber || "";font.pixelSize:10;color:row.playing ? Theme.accent : Theme.frosted ? Theme.muted : "#575864";horizontalAlignment:Text.AlignHCenter}
        Cover {objectName:"trackCover-"+row.entry.key;color:row.isLocal ? Qt.alpha(Theme.text,.04) : "#24222c";placeholderSize:row.isLocal ? 20 : 18;placeholderColor:row.isLocal ? Theme.muted : "#777777";Layout.preferredWidth:row.queued ? 38 : row.isLocal ? 42 : 39;Layout.preferredHeight:Layout.preferredWidth;radius:row.queued ? 5 : row.isLocal ? 7 : 5;imageKey:row.entry.image || "";pixelSize:56;visible:!row.queued || row.isLocal || !!row.entry.image;transform:Translate {y:row.queued ? -.5 : 0}}
        ColumnLayout {
            Layout.fillWidth:true;Layout.minimumWidth:0;spacing:row.queued ? 5 : 4
            transform:Translate {y:!row.queued && !row.isLocal ? -.5 : 0}
            TextLink {enabled:!row.selecting;onClicked:row.app.openDetails(row.entry);objectName:"trackTitle-"+row.entry.key;Layout.fillWidth:true;Layout.preferredHeight:row.queued ? 14 : 15;text:row.entry.title || "";textColor:row.playing ? Theme.accent : Theme.text;font.pixelSize:row.queued ? 12 : 13;font.weight:Font.Medium}
            ArtistCredit {Layout.fillWidth:true;Layout.preferredHeight:row.queued ? 12 : 13;app:row.app;entry:row.entry;linksEnabled:!row.selecting;fallbackText:row.descriptionText;suffix:row.queued && row.entry.manual ? Theme.t(" · Добавлено тобой") : "";pixelSize:row.queued ? 10 : 11;textColor:row.queued && !Theme.frosted ? "#6f6979" : Theme.muted}
        }
        Rectangle {visible:row.queued && !!row.entry.selected;Layout.preferredWidth:5;Layout.preferredHeight:5;radius:2.5;color:Theme.accent}
        T {visible:!row.queued;Layout.rightMargin:app.compact ? 0 : 15;text:row.entry.duration || "";font.pixelSize:app.compact ? 9 : 10;color:Theme.frosted ? Theme.muted : "#5d5e69"}
        IconLabel {visible:!row.queued && !row.browseResult;width:15;height:15;icon.source:"qrc:/icons/play-outline.svg";icon.width:15;icon.height:15;icon.color:"#6b647a"}
    }
    IconButton {
        anchors.right:parent.right;anchors.rightMargin:app.compact ? 0 : 8;anchors.verticalCenter:parent.verticalCenter
        visible:row.browseResult && !!row.entry.playlist
        readonly property bool current:visible && row.entry.playlist===app.vm.playingPlaylist && !!app.vm.active
        glyph:current && !app.vm.paused ? "pause-filled" : "play-filled"
        text:current && !app.vm.paused ? Theme.t("Пауза") : Theme.t("Слушать")
        enabled:!app.vm.resolving && !app.vm.queueLoading
        onClicked:if(current)backend.command("toggle");else backend.command("play",{key:row.entry.key})
    }
    IconButton {id:trackActions;objectName:"trackMenu-"+row.entry.key;anchors.right:parent.right;anchors.rightMargin:app.compact ? 0 : 8;anchors.verticalCenter:parent.verticalCenter;visible:!row.queued && !row.isLocal && !row.browseResult;implicitWidth:32;implicitHeight:36;buttonRadius:8;iconSize:19;glyph:"more";text:Theme.t("Действия с треком: ")+(row.entry.title || "");onClicked:row.actions().openBelow(trackActions,5)}
    Loader {
        anchors.right:parent.right;anchors.rightMargin:app.compact ? 0 : 8;anchors.verticalCenter:parent.verticalCenter
        active:!row.queued && row.isLocal
        sourceComponent:Row {spacing:3
            IconButton {implicitWidth:30;implicitHeight:30;glyph:"list-start";iconSize:17;text:Theme.t("Воспроизвести следующим");onClicked:backend.command("enqueue",{key:row.entry.key,next:true})}
            IconButton {implicitWidth:30;implicitHeight:30;glyph:"list-plus";iconSize:17;text:Theme.t("Добавить в очередь");onClicked:backend.command("enqueue",{key:row.entry.key})}
        }
    }
    Loader {
        anchors.right:parent.right;anchors.rightMargin:4;anchors.verticalCenter:parent.verticalCenter
        active:row.queued
        sourceComponent:Row {spacing:2
            visible:row.queued && !row.selecting && !row.entry.selected
            opacity:row.hovered || row.activeFocus || removeQueued.activeFocus || grip.activeFocus || dragMouse.pressed ? 1 : 0
            Behavior on opacity {enabled:Theme.motion && row.visible;NumberAnimation {duration:Theme.feedbackDuration;onDurationChanged:if(duration===0 && running)complete()}}
            enabled:opacity>0
            IconButton {id:removeQueued;objectName:"queueRemove"+row.entry.index;implicitWidth:24;implicitHeight:30;buttonRadius:4;hoverBackground:false;focusOutlineWidth:1;focusOutlineOffset:1;iconSize:15;glyph:"close";text:Theme.t("Убрать из очереди");opacity:hovered || activeFocus ? 1 : .6;onClicked:backend.command("remove-queued",{positions:[row.entry.index],generation:row.entry.generation})}
            IconButton {id:grip;objectName:row.queued ? "queueGrip"+row.entry.index : "";visible:row.entry.index>app.vm.queueIndex;implicitWidth:24;implicitHeight:30;buttonRadius:4;hoverBackground:false;focusOutlineWidth:1;focusOutlineOffset:1;iconSize:16;glyph:"grip";text:Theme.t("Перетащить: ")+(row.entry.title || Theme.t("трек"));opacity:hovered || activeFocus ? 1 : .6
                Keys.onPressed:event=>{if(event.key===Qt.Key_Up || event.key===Qt.Key_Down){event.accepted=true;let to=row.entry.index+(event.key===Qt.Key_Up ? -1 : 1);if(to>app.vm.queueIndex && to<app.vm.queueCount)backend.command("move-queued",{from:row.entry.index,to:to,generation:row.entry.generation})}}
                MouseArea {id:dragMouse;z:2;anchors.fill:parent;preventStealing:true;cursorShape:pressed ? Qt.ClosedHandCursor : Qt.OpenHandCursor
                    onPressed:mouse=>{grip.forceActiveFocus();if(row.queueController)row.queueController.beginDrag(row.entry,grip,Qt.point(mouse.x,mouse.y))}
                    onPositionChanged:mouse=>{if(pressed && row.queueController)row.queueController.updateDrag(grip,Qt.point(mouse.x,mouse.y))}
                    onReleased:if(row.queueController)row.queueController.finishDrag()
                    onCanceled:if(row.queueController)row.queueController.cancelDrag()
                }
            }
        }
    }
    Component {
        id:menuComponent
        UiMenu {
            UiMenuItem {shown:row.queued;icon.source:"qrc:/icons/play-filled.svg"; text: Theme.t("Слушать"); onTriggered: {if(row.queued)backend.command("select",{index:row.entry.index,generation:row.entry.generation});else app.perform(row.entry)} }
            UiMenuItem {icon.source:"qrc:/icons/list-start.svg"; text:Theme.t("Воспроизвести следующим"); shown:!row.queued; onTriggered:backend.command("enqueue",{key:row.entry.key,next:true}) }
            UiMenuItem {icon.source:"qrc:/icons/list-plus.svg"; text:Theme.t("Добавить в очередь"); shown:!row.queued; onTriggered:backend.command("enqueue",{key:row.entry.key}) }
            UiMenuItem { text:Theme.t("Поделиться"); shown:row.queued && row.entry.source!=="local";icon.source:"qrc:/icons/share.svg"; onTriggered:backend.command("share",{key:row.entry.key,generation:row.entry.generation || app.vm.playbackGeneration}) }
            UiMenuItem {icon.source:"qrc:/icons/plus.svg"; text:Theme.t("Добавить в плейлист"); shown:row.entry.source!=="local"; onTriggered:app.addToPlaylist(row.entry.key) }
            UiMenuItem {
                shown:!!row.entry.key && !!row.entry.artists?.length && !row.browseResult
                text:Theme.t("Пропускать артиста") + " · " + (row.entry.artists?.[0] || "")
                onTriggered:backend.command("ban-artist",{key:row.entry.key,artist:row.entry.artists[0]})
            }
            UiMenuItem {text:Theme.t("В банлист");shown:!!row.entry.key;onTriggered:backend.command("ban-track",{key:row.entry.key})}
            MenuSeparator {visible:row.editablePlaylist;implicitHeight:row.editablePlaylist ? 9 : 0;height:implicitHeight;topPadding:4;bottomPadding:4;contentItem:Rectangle {implicitHeight:1;color:Theme.line}}
            UiMenuItem {icon.source:"qrc:/icons/arrow-up.svg";text:Theme.t("Переместить выше");shown:row.editablePlaylist && row.playlistCanMoveUp;enabled:!app.vm.playlistBusy;onTriggered:backend.command("playlist-item",{key:row.entry.key,generation:app.vm.pageGeneration,operation:"up"})}
            UiMenuItem {icon.source:"qrc:/icons/arrow-down.svg";text:Theme.t("Переместить ниже");shown:row.editablePlaylist && row.playlistCanMoveDown;enabled:!app.vm.playlistBusy;onTriggered:backend.command("playlist-item",{key:row.entry.key,generation:app.vm.pageGeneration,operation:"down"})}
            UiMenuItem {icon.source:"qrc:/icons/trash.svg";text:Theme.t("Убрать из плейлиста");shown:row.editablePlaylist;enabled:!app.vm.playlistBusy;onTriggered:backend.command("playlist-item",{key:row.entry.key,generation:app.vm.pageGeneration,operation:"remove"})}
            UiMenuItem { text: Theme.t("Выше"); shown:row.queued; enabled: row.entry.index>app.vm.queueIndex+1; onTriggered: backend.command("move-queued",{from:row.entry.index,to:row.entry.index-1,generation:row.entry.generation}) }
            UiMenuItem { text: Theme.t("Ниже"); shown:row.queued; enabled: row.entry.index>app.vm.queueIndex && row.entry.index<app.vm.queueCount-1; onTriggered: backend.command("move-queued",{from:row.entry.index,to:row.entry.index+1,generation:row.entry.generation}) }
            UiMenuItem { text: Theme.t("Убрать из очереди"); shown:row.queued; enabled: row.entry.index!==app.vm.queueIndex; onTriggered: backend.command("remove-queued",{positions:[row.entry.index],generation:row.entry.generation}) }
        }
    }
    TapHandler { enabled:!row.browseResult; acceptedButtons: Qt.RightButton; onTapped: row.actions().popup() }
        onClicked: {if(selecting)selectionToggled();else if (queued) backend.command("select", {index:entry.index, generation:entry.generation}); else if(entry.available!==false) app.perform(entry) }
        Accessible.name: entry.title || Theme.t("Трек")
    }

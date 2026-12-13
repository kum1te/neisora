import Neisora 1.0
import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import QtQuick.Controls.impl

Item {
    id: page
    required property var app
    readonly property bool routeActive:page.app.page==="local" && !page.app.settingsOpen
    readonly property real contentHeight:tracks.contentHeight
    readonly property var filter:tracks.headerItem ? tracks.headerItem.filterField : null
    readonly property var artist:tracks.headerItem ? tracks.headerItem.artistField : null
    readonly property var album:tracks.headerItem ? tracks.headerItem.albumField : null
    property bool syncingFilters:false
    property bool queryPending:false
    function updateFilters() {
        if(!filter || !artist || !album)return
        backend.command("local", {query:filter.text,artist:artist.currentIndex > 0 ? artist.currentText : "",album:album.currentIndex > 0 ? album.currentText : ""})
    }
    function syncFilters() {
        if(!visible || !filter || !artist || !album)return
        const query=page.app.vm.localQuery || ""
        if(queryPending && query===filter.text)queryPending=false
        if(!filter.activeFocus && !queryPending) {syncingFilters=true;filter.text=query;syncingFilters=false}
        let performer=page.app.vm.localArtist || "",record=page.app.vm.localAlbum || ""
        artist.currentIndex=Math.max(0,artist.model.indexOf(performer))
        album.currentIndex=Math.max(0,album.model.indexOf(record))
    }
    onRouteActiveChanged:if(!routeActive){filterDelay.stop();queryPending=false}
    onVisibleChanged:if(visible)syncFilters()
    Connections {target:backend;function onStateChanged(){page.syncFilters()}}
    Timer { id: filterDelay; interval: 220; onTriggered: page.updateFilters() }
    GridView {
        id:tracks
        onContentYChanged:page.app.dismissContextMenus()
        anchors.fill:parent;anchors.rightMargin:-columnGap;clip:true;reuseItems:true;cacheBuffer:244
        readonly property int columnGap:page.app.width>=1250 ? 20 : 3
        property int columns:Math.max(1,Math.floor((page.width+columnGap)/(400+columnGap)))
        cellWidth:width/columns;cellHeight:Theme.localRowHeight+Theme.trackRowGap
        model:backend.library
        Connections {target:backend.library;function onModelReset(){Qt.callLater(function(){tracks.positionViewAtBeginning()})}}
        onHeaderItemChanged:Qt.callLater(function(){tracks.positionViewAtBeginning()})
        onColumnsChanged:Qt.callLater(function(){tracks.positionViewAtBeginning()})
        ScrollBar.vertical:UiScrollBar {parent:page;x:page.width+page.app.scrollbarOffset;y:tracks.y;height:tracks.height;width:6;visible:page.visible && !page.app.queueOverlay && size<1}
        header:Column {
            property alias filterField:filter
            property alias artistField:artist
            property alias albumField:album
            width:page.width;spacing:0;topPadding:page.app.contentTop
            RowLayout {width:parent.width;spacing:14
                Column {Layout.fillWidth:true;spacing:10
                    T {text:Theme.t("ТВОЯ ЛОКАЛЬНАЯ КОЛЛЕКЦИЯ");color:Theme.eyebrowColor;font.pixelSize:9;font.letterSpacing:2.1;font.weight:Font.DemiBold}
                    T {width:parent.width;text:Theme.t("На устройстве");cssLineHeight:1.2;height:Math.max(1,lineCount)*font.pixelSize*1.2;font.pixelSize:page.app.mobile ? 29 : 32;font.weight:Theme.cssWeight(630);font.letterSpacing:-1.2}
                }
                LocalActions {visible:page.width>700}
            }
            LocalActions {visible:page.width<=700;width:parent.width;topPadding:12}
            Item {width:1;height:28}
            Flow {
                id:filters
                width:parent.width;spacing:12
                UiTextField {
                    id:filter;objectName:"localFilter"
                    width:filters.width>=684 ? filters.width-484 : filters.width>=442 ? filters.width-242 : filters.width
                    implicitHeight:41;leftPadding:41
                    placeholderText:Theme.t("Название, исполнитель, альбом")
                    background:Rectangle {radius:11;color:Theme.surface;border.width:1;border.color:filter.activeFocus ? Theme.accent : Theme.line}
                    IconLabel {x:15;y:(parent.height-17)/2;width:17;height:17;icon.source:"qrc:/icons/search.svg";icon.width:17;icon.height:17;icon.color:Theme.muted}
                    onTextChanged:if(!page.syncingFilters){page.queryPending=true;filterDelay.restart()}
                }
                UiComboBox {id:artist;width:230;implicitHeight:filters.width>=442 ? 41 : 38;cornerRadius:11;panelColor:Theme.surface;model:[Theme.t("Все исполнители")].concat(page.app.vm.localArtists || []);onActivated:{album.currentIndex=0;page.updateFilters()}}
                UiComboBox {id:album;width:230;implicitHeight:filters.width>=684 ? 41 : 38;cornerRadius:11;panelColor:Theme.surface;model:[Theme.t("Все альбомы")].concat(page.app.vm.localAlbums || []);onActivated:page.updateFilters()}
            }
            T {width:parent.width;topPadding:18;bottomPadding:18;height:Math.max(1,lineCount)*14+36;font.pixelSize:12;cssLineHeight:14/12;color:Theme.muted;wrapMode:Text.WordWrap;elide:Text.ElideNone;text:page.app.vm.localScanning ? Theme.t("Обновляем коллекцию…") : (page.app.vm.localTotal || 0)+Theme.t(" треков")+((page.app.vm.localFolders || []).some(folder=>!folder.available) ? Theme.t(" · Есть отключённые папки") : "")}
            Item {
                width:parent.width;height:Math.max(page.app.compact ? 260 : 450,emptyCopy.implicitHeight);visible:backend.library.count===0
                Column {id:emptyCopy;anchors.centerIn:parent;width:Math.min(parent.width,500);spacing:20
                    IconLabel {anchors.horizontalCenter:parent.horizontalCenter;width:42;height:42;icon.source:"qrc:/icons/folder-open.svg";icon.width:42;icon.height:42;icon.color:"#8b719f"}
                    T {width:parent.width;text:filter.text || artist.currentIndex>0 || album.currentIndex>0 ? Theme.t("Ничего не нашлось") : Theme.t("Музыка, которая всегда с тобой");font.pixelSize:23;font.weight:Font.Medium;horizontalAlignment:Text.AlignHCenter;wrapMode:Text.WordWrap;elide:Text.ElideNone}
                    T {width:parent.width;text:filter.text || artist.currentIndex>0 || album.currentIndex>0 ? Theme.t("Попробуй изменить поиск или фильтры.") : Theme.t("Подключи папку с MP3, FLAC, M4A, Ogg, Opus или WAV. Музыка будет доступна без интернета.");font.pixelSize:12;color:Theme.muted;horizontalAlignment:Text.AlignHCenter;wrapMode:Text.WordWrap;elide:Text.ElideNone;cssLineHeight:1.9}
                    UiButton {anchors.horizontalCenter:parent.horizontalCenter;visible:!(page.app.vm.localFolders || []).length;text:Theme.t("Выбрать папку с музыкой");primary:true;icon.source:"qrc:/icons/folder-plus.svg";onClicked:page.app.addMusicFolder()}
                }
            }
        }
        delegate:TrackRow {required property var track;width:tracks.cellWidth-tracks.columnGap;height:Theme.localRowHeight;entry:track;app:page.app}
        footer:Column {
            width:page.width;spacing:18
            Item {width:parent.width;height:more.visible ? 76 : 0
                UiButton {id:more;anchors.centerIn:parent;visible:page.app.vm.localTotal>page.app.vm.localLoaded;text:Theme.t("Ещё треки");onClicked:backend.command("more-local")}
            }
            T {width:parent.width;visible:!!Theme.t(page.app.vm.localWarning);text:Theme.t(page.app.vm.localWarning) || "";font.pixelSize:12;color:Theme.muted;wrapMode:Text.WordWrap;elide:Text.ElideNone}
            Item {width:1;height:24}
        }
    }
    component LocalActions:Flow {
        spacing:9
        width:folders.implicitWidth+add.implicitWidth+9
        UiButton {id:folders;text:Theme.t("Папки");icon.source:"qrc:/icons/settings.svg";icon.width:16;icon.height:16;onClicked:backend.command("settings")}
        UiButton {id:add;text:Theme.t("Добавить папку");primary:true;icon.source:"qrc:/icons/folder-plus.svg";icon.width:16;icon.height:16;onClicked:page.app.addMusicFolder()}
    }
}

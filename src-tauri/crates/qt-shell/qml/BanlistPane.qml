import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

ColumnLayout {
    id:pane
    required property var app
    required property bool routeActive
    property string filter:"songs"
    property string savedFilter:"all"
    readonly property var vm:backend.state
    readonly property var entries:vm.bans?.entries || []
    readonly property var saved:entries.filter(e=>savedFilter==="all" || (savedFilter==="artists")==e.id.startsWith("artist:"))
    spacing:12
    function submit(){backend.command("ban-search",{query:routeActive ? query.text.trim() : "",filter:filter})}
    function contains(item){
        if(item.kind!=="artist")return entries.some(e=>e.id===item.id)
        return entries.some(e=>e.id==="artist:"+item.id || e.id.startsWith("artist:") && !e.channel && e.title.toLocaleLowerCase()===item.title.toLocaleLowerCase())
    }
    onRouteActiveChanged:if(!routeActive){debounce.stop();submit()}
    Component.onDestruction:backend.command("ban-search",{query:"",filter:filter})
    RowLayout {
        Layout.fillWidth:true
        UiTextField {
            id:query;objectName:"banSearchInput";Layout.fillWidth:true;Layout.minimumWidth:0
            placeholderText:pane.filter==="artists" ? Theme.t("Найти артиста…") : Theme.t("Найти трек…")
            maximumLength:512
            onTextEdited:debounce.restart()
            onAccepted:{debounce.stop();pane.submit()}
        }
        IconButton {glyph:"search";text:Theme.t("Найти");onClicked:{debounce.stop();pane.submit()}}
    }
    RowLayout {
        spacing:6
        Repeater {
            model:[{id:"songs",label:Theme.t("Треки")},{id:"artists",label:Theme.t("Артисты")}]
            UiButton {required property var modelData;objectName:"banFilter-"+modelData.id;text:modelData.label;primary:pane.filter===modelData.id;implicitHeight:30;onClicked:{pane.filter=modelData.id;debounce.stop();pane.submit()}}
        }
        Item {Layout.fillWidth:true}
        UiBusyIndicator {visible:!!pane.vm.banSearchLoading;running:visible;implicitWidth:20;implicitHeight:20}
    }
    Timer {id:debounce;interval:400;onTriggered:pane.submit()}
    T {
        Layout.fillWidth:true
        visible:!!pane.vm.banSearchError || !!pane.vm.banSearchDone && !pane.vm.banResults?.length
        text:pane.vm.banSearchError ? Theme.t(pane.vm.banSearchError) : Theme.t("Ничего не нашлось")
        color:Theme.muted;font.pixelSize:12;wrapMode:Text.WordWrap;elide:Text.ElideNone
    }
    ListView {
        objectName:"banSearchResults"
        Layout.fillWidth:true;Layout.preferredHeight:Math.min(count*62,310)
        visible:count>0
        model:pane.vm.banResults || [];clip:true;reuseItems:true
        ScrollBar.vertical:UiScrollBar {}
        delegate:RowLayout {
            id:result
            required property var modelData
            width:ListView.view.width;height:62;spacing:10
            Cover {Layout.preferredWidth:40;Layout.preferredHeight:40;pixelSize:80;imageKey:result.modelData.image;radius:result.modelData.kind==="artist" ? 20 : 6}
            ColumnLayout {Layout.fillWidth:true;Layout.minimumWidth:0;spacing:3
                T {Layout.fillWidth:true;text:result.modelData.title;font.pixelSize:12}
                T {Layout.fillWidth:true;text:result.modelData.subtitle;font.pixelSize:10;color:Theme.muted}
            }
            IconButton {
                objectName:"banAdd-"+result.modelData.id
                readonly property bool added:pane.contains(result.modelData)
                glyph:added ? "check" : "plus";text:added ? Theme.t("В банлисте") : Theme.t("Добавить в банлист")
                enabled:!added
                onClicked:backend.command(result.modelData.kind==="artist" ? "ban-artist" : "ban-track",result.modelData.kind==="artist" ? {key:result.modelData.key,artist:result.modelData.title} : {key:result.modelData.key})
            }
        }
    }
    Rectangle {Layout.fillWidth:true;Layout.topMargin:4;height:1;color:Theme.line}
    RowLayout {
        Layout.fillWidth:true;spacing:6
        T {text:Theme.t("В банлисте")+" · "+pane.entries.length;font.pixelSize:12;Layout.fillWidth:true}
        UiComboBox {objectName:"banSavedFilter";model:[Theme.t("Все"),Theme.t("Треки"),Theme.t("Артисты")];onActivated:pane.savedFilter=["all","songs","artists"][currentIndex]}
    }
    T {visible:pane.entries.length===0;Layout.fillWidth:true;text:Theme.t("Найди трек или артиста выше либо добавь через меню трека.");font.pixelSize:11;color:Theme.muted;wrapMode:Text.WordWrap;elide:Text.ElideNone}
    ListView {
        objectName:"banSavedEntries"
        Layout.fillWidth:true;Layout.preferredHeight:Math.min(count*48,288)
        model:pane.saved;clip:true;reuseItems:true
        ScrollBar.vertical:UiScrollBar {}
        delegate:RowLayout {
            required property var modelData
            width:ListView.view.width;height:48
            ColumnLayout {Layout.fillWidth:true;Layout.minimumWidth:0;spacing:3
                T {Layout.fillWidth:true;text:modelData.title;font.pixelSize:12}
                T {Layout.fillWidth:true;text:modelData.id.startsWith("artist:") ? Theme.t("Артист · все треки") : modelData.artist;font.pixelSize:10;color:Theme.muted}
            }
            IconButton {glyph:"trash";text:Theme.t("Убрать из банлиста");onClicked:backend.command("unban-track",{id:modelData.id})}
        }
    }
}

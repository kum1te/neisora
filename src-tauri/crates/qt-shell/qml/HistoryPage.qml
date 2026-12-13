import Neisora 1.0
import QtQuick
import QtQuick.Controls
import QtQuick.Controls.impl
import QtQuick.Layouts
ListView {
    id:page
    required property var app
    readonly property bool routeActive:app.page==="history" && !app.settingsOpen
    property string query:""
    property bool confirming:false
    onContentYChanged:app.dismissContextMenus()
    readonly property var entries:{if(!routeActive)return [];let rows=[];for(let section of app.sections)for(let entry of section.items || [])rows.push(entry);return rows}
    readonly property var filtered:entries.filter(entry=>(entry.title+" "+entry.subtitle).toLocaleLowerCase().includes(query.trim().toLocaleLowerCase()))
    clip:true;reuseItems:true;cacheBuffer:186;spacing:0
    model:filtered
    function date(value){return new Date((value || 0)*1000).toLocaleDateString(Qt.locale(Theme.english ? "en_US" : "ru_RU"),Theme.t("d MMMM yyyy 'г.'"))}
    onRouteActiveChanged:if(routeActive){confirming=false;query="";Qt.callLater(function(){page.positionViewAtBeginning()})}
    onQueryChanged:Qt.callLater(function(){page.positionViewAtBeginning()})
    ScrollBar.vertical:UiScrollBar {parent:page.parent;x:page.x+page.width+app.scrollbarOffset;y:page.y;height:page.height;width:6;visible:page.visible && !app.queueOverlay && size<1}
    header:Column {
        onHeightChanged:if(page.contentY<=0 && !page.moving && !page.dragging)Qt.callLater(function(){page.positionViewAtBeginning()})
        width:page.width;spacing:0;topPadding:app.contentTop
        RowLayout {width:parent.width;spacing:14
            Column {Layout.fillWidth:true;spacing:10
                T {text:Theme.t("ТВОЯ МУЗЫКАЛЬНАЯ ПАМЯТЬ");font.pixelSize:9;font.weight:Font.DemiBold;font.letterSpacing:2.1;color:Theme.eyebrowColor}
                T {text:Theme.t("История");cssLineHeight:1.2;height:Math.max(1,lineCount)*font.pixelSize*1.2;font.pixelSize:app.mobile ? 29 : 32;font.weight:Theme.cssWeight(630);font.letterSpacing:-1.2}
            }
            ClearActions {visible:page.width>620 && page.entries.length>0}
        }
        ClearActions {visible:page.width<=620 && page.entries.length>0;topPadding:12}
        T {width:parent.width;topPadding:16;bottomPadding:26;text:Theme.t("Последние 500 прослушиваний в neisora. Хранятся только на этом устройстве.");font.pixelSize:13;color:Theme.muted;wrapMode:Text.WordWrap;elide:Text.ElideNone;cssLineHeight:1.6}
        UiTextField {
            width:Math.min(440,parent.width);implicitHeight:43;leftPadding:43
            visible:page.entries.length>0;text:page.query;placeholderText:Theme.t("Найти в истории");font.pixelSize:13
            onTextEdited:page.query=text
            background:Rectangle {radius:12;color:Theme.surface;border.width:1;border.color:parent.activeFocus ? Theme.accent : Theme.line}
            IconLabel {x:16;y:(parent.height-17)/2;width:17;height:17;icon.source:"qrc:/icons/search.svg";icon.width:17;icon.height:17;icon.color:Theme.muted}
        }
        Item {width:parent.width;height:Math.max(app.compact ? 260 : 450,emptyCopy.implicitHeight);visible:page.filtered.length===0
            Column {id:emptyCopy;anchors.centerIn:parent;width:Math.min(parent.width,500);spacing:20
                IconLabel {anchors.horizontalCenter:parent.horizontalCenter;width:38;height:38;icon.source:"qrc:/icons/"+(page.query ? "search" : "history")+".svg";icon.width:38;icon.height:38;icon.color:"#8b719f"}
                T {width:parent.width;text:page.query ? Theme.t("Ничего не нашлось") : Theme.t("Здесь будет твоя музыка");font.pixelSize:23;font.weight:Font.Medium;horizontalAlignment:Text.AlignHCenter;wrapMode:Text.WordWrap;elide:Text.ElideNone}
                T {width:parent.width;text:Theme.t("Треки появятся после пяти секунд воспроизведения.");visible:!page.query;font.pixelSize:12;color:Theme.muted;horizontalAlignment:Text.AlignHCenter;wrapMode:Text.WordWrap;elide:Text.ElideNone;cssLineHeight:1.9}
            }
        }
    }
    delegate:Column {
        id:entry
        required property int index
        required property var modelData
        width:page.width
        readonly property bool newDate:index<=0 || !page.filtered[index-1] || page.date(modelData.playedAt)!==page.date(page.filtered[index-1].playedAt)
        Item {width:parent.width;height:entry.newDate ? 61 : 0;visible:entry.newDate
            T {y:30;text:page.date(entry.modelData.playedAt);font.pixelSize:16;font.weight:Font.Bold}
        }
        ItemDelegate {
            id:row;objectName:"historyRow-"+entry.modelData.key;width:parent.width;height:entry.modelData.source==="local" ? Theme.localRowHeight : Theme.songRowHeight;padding:8;leftPadding:app.compact ? 4 : 12;rightPadding:leftPadding
            readonly property bool playing:app.current.id===entry.modelData.id
            background:Rectangle {radius:9;color:row.playing ? Qt.alpha(Theme.accent,Theme.frosted ? .16 : .05) : row.hovered ? Theme.frosted ? Qt.alpha(Theme.accent,.08) : "#05ffffff" : "transparent"}
            contentItem:RowLayout {spacing:app.compact ? 8 : 13
                T {visible:!app.compact;Layout.preferredWidth:21;text:row.playing ? "♪" : entry.index+1;horizontalAlignment:Text.AlignHCenter;font.pixelSize:10;color:row.playing ? Theme.accent : Theme.muted}
                Cover {color:entry.modelData.source==="local" ? Qt.alpha(Theme.text,.04) : "#24222c";placeholderSize:entry.modelData.source==="local" ? 20 : 18;placeholderColor:entry.modelData.source==="local" ? Theme.muted : "#777777";Layout.preferredWidth:entry.modelData.source==="local" ? 42 : 39;Layout.preferredHeight:Layout.preferredWidth;radius:entry.modelData.source==="local" ? 7 : 5;imageKey:entry.modelData.image || "";pixelSize:56}
                ColumnLayout {Layout.fillWidth:true;Layout.minimumWidth:0;spacing:4
                    transform:Translate {y:entry.modelData.source==="local" ? 0 : -.5}
                    T {Layout.fillWidth:true;Layout.preferredHeight:15;verticalAlignment:Text.AlignVCenter;text:entry.modelData.title;font.pixelSize:13;font.weight:Font.Medium;color:row.playing ? Theme.accent : Theme.text}
                    T {Layout.fillWidth:true;Layout.preferredHeight:13;verticalAlignment:Text.AlignVCenter;text:entry.modelData.subtitle;font.pixelSize:11;color:Theme.muted}
                }
                T {text:new Date((entry.modelData.playedAt || 0)*1000).toLocaleTimeString(Qt.locale(Theme.english ? "en_US" : "ru_RU"),"hh:mm");font.pixelSize:12;color:Theme.muted}
                IconLabel {width:15;height:15;icon.source:"qrc:/icons/play-outline.svg";icon.width:15;icon.height:15;icon.color:"#6b647a"}
            }
            onClicked:app.perform(entry.modelData)
        }
    }
    component ClearActions:Flow {
        spacing:8
        readonly property real naturalWidth:clearButton.implicitWidth+(cancelButton.visible ? cancelButton.implicitWidth+spacing : 0)
        width:naturalWidth;Layout.preferredWidth:naturalWidth
        UiButton {id:clearButton;implicitHeight:39;objectName:"historyClearButton";text:page.confirming ? Theme.t("Да, очистить историю") : Theme.t("Очистить");icon.source:"qrc:/icons/trash.svg";icon.width:15;icon.height:15;onClicked:{if(page.confirming){backend.command("clear-history");page.confirming=false}else page.confirming=true}}
        UiButton {id:cancelButton;implicitHeight:39;text:Theme.t("Отмена");visible:page.confirming;onClicked:page.confirming=false}
    }
}

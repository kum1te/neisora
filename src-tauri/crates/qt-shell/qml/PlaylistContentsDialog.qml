import Neisora 1.0
import QtQuick
import QtQuick.Controls
import QtQuick.Controls.impl
import QtQuick.Layouts
UiDialog {
    id:dialog
    initialFocusItem:picking ? closeButton : query
    required property var app
    property var vm:backend.state
    property var rowsModel:backend.choices
    signal chooseRequested(string key)
    onChooseRequested:key=>backend.command("playlist-choose",{key:key})
    property bool picking:vm.choicesMode==="pick"
    property bool retainForCreation:false
    property string contextToken:"0"
    property string pageGeneration:"0"
    property string targetTitle:""
    readonly property string emptyHint:vm.choicesLoading ? Theme.t("Ищем треки…") : vm.choicesSearched ? Theme.t("Треки не найдены. Попробуй другое название или исполнителя.") : Theme.t("Найди музыку и добавляй треки кнопкой + справа.")
    closePolicy:vm.choicesBusy ? Popup.NoAutoClose : Popup.CloseOnEscape
    function resetContext(){retainForCreation=false;pageGeneration=String(vm.pageGeneration || "0");contextToken=String(vm.choicesContext || "0");targetTitle=vm.choicesTitle || app.heading;query.text="";scroll.contentY=0;results.contentY=0}
    function show(){resetContext();open()}
    onOpened:resetContext()
    onClosed:if(!retainForCreation)backend.command("playlist-close",{generation:contextToken})
    function search(){if(!vm.choicesBusy && !vm.choicesLoading && query.text.trim())backend.command("playlist-search",{query:query.text.trim()})}
    contentItem:DialogScroll {
        id:scroll
        objectName:"playlistContentsScroll"
        implicitHeight:Math.min(content.implicitHeight+contentPadding*2,dialog.maximumContentHeight)
        contentHeight:content.implicitHeight+contentPadding*2
        ColumnLayout {
            id:content
            width:scroll.availableContentWidth;spacing:0
            RowLayout {Layout.fillWidth:true;Layout.bottomMargin:20;spacing:12
                ColumnLayout {Layout.fillWidth:true;spacing:10
                    T {text:"YOUTUBE MUSIC";font.pixelSize:9;font.weight:Theme.cssWeight(600);font.letterSpacing:2.1;color:Theme.eyebrowColor}
                    T {text:dialog.picking ? Theme.t("Добавить в плейлист") : Theme.t("Добавить треки");font.pixelSize:23;font.weight:Font.Bold;Layout.fillWidth:true;wrapMode:Text.WordWrap;elide:Text.ElideNone}
                }
                IconButton {id:closeButton;Layout.alignment:Qt.AlignTop;glyph:"close";text:Theme.t("Закрыть");enabled:!dialog.vm.choicesBusy;onClicked:dialog.close()}
            }
            T {Layout.fillWidth:true;Layout.preferredHeight:font.pixelSize*cssLineHeight*lineCount;text:Theme.t(dialog.vm.choicesError) || "";visible:text.length>0;color:"#ffaaaa";font.pixelSize:13;cssLineHeight:1.6;wrapMode:Text.WordWrap;elide:Text.ElideNone}
            T {Layout.fillWidth:true;Layout.preferredHeight:font.pixelSize*cssLineHeight*lineCount;text:dialog.picking ? dialog.targetTitle : Theme.t("В плейлист «")+dialog.targetTitle+Theme.t("» · поиск в YouTube Music");wrapMode:Text.WordWrap;font.pixelSize:12;color:Theme.muted;cssLineHeight:1.6;elide:Text.ElideNone}
            RowLayout {visible:!dialog.picking;Layout.fillWidth:true;Layout.preferredHeight:45;spacing:8
                UiTextField {id:query;Layout.fillWidth:true;Layout.preferredHeight:45;leftPadding:13;rightPadding:queryClear.visible ? 36 : 13;font.pixelSize:16;placeholderText:Theme.t("Трек или исполнитель");Accessible.name:Theme.t("Найти треки для плейлиста");maximumLength:200;enabled:!dialog.vm.choicesBusy;onTextEdited:backend.command("playlist-reset-search");onAccepted:dialog.search()
                    background:Rectangle {radius:10;color:Theme.background;border.width:1;border.color:Theme.line}
                    IconButton {id:queryClear;anchors.right:parent.right;anchors.rightMargin:8;anchors.verticalCenter:parent.verticalCenter;width:20;height:20;glyph:"close";iconSize:14;text:Theme.t("Очистить поиск");focusPolicy:Qt.NoFocus;hoverBackground:false;visible:query.text.length>0;onClicked:{query.clear();backend.command("playlist-reset-search");query.forceActiveFocus(Qt.MouseFocusReason)}}
                }
                UiButton {id:searchButton;text:Theme.t("Найти треки");display:AbstractButton.IconOnly;icon.source:"qrc:/icons/search.svg";icon.width:18;icon.height:18;Layout.preferredWidth:54;Layout.preferredHeight:45;enabled:!dialog.vm.choicesBusy && !dialog.vm.choicesLoading && query.text.trim().length>0;onClicked:dialog.search()
                    contentItem:Item {implicitWidth:18;implicitHeight:18
                        IconLabel {anchors.centerIn:parent;visible:!dialog.vm.choicesLoading;icon:searchButton.icon;display:AbstractButton.IconOnly}
                        UiBusyIndicator {anchors.centerIn:parent;width:18;height:18;visible:!!dialog.vm.choicesLoading;running:visible;palette.dark:searchButton.palette.buttonText}
                    }
                }
            }
            UiButton {text:Theme.t("Создать плейлист");icon.source:"qrc:/icons/plus.svg";icon.width:17;icon.height:17;Layout.preferredHeight:41;visible:dialog.picking;enabled:!dialog.vm.choicesBusy;onClicked:dialog.app.createPlaylistForChoice()}
            ListView {
                id:results
                Layout.fillWidth:true;Layout.topMargin:dialog.picking ? 18 : 14
                Layout.preferredHeight:Math.min(dialog.parent.height*.4,count>0 || dialog.picking && dialog.vm.choicesLoading ? contentHeight : emptyText.font.pixelSize*emptyText.cssLineHeight*emptyText.lineCount)
                clip:true;reuseItems:true;cacheBuffer:150;model:dialog.rowsModel;spacing:dialog.picking ? 4 : 0
                keyNavigationEnabled:false
                Keys.onPressed:event=>{
                    const bar=results.ScrollBar.vertical
                    if(event.key===Qt.Key_Up)bar.decrease()
                    else if(event.key===Qt.Key_Down)bar.increase()
                    else if(event.key===Qt.Key_PageUp)bar.position=Math.max(0,bar.position-results.height/Math.max(1,results.contentHeight))
                    else if(event.key===Qt.Key_PageDown)bar.position=Math.min(1-bar.size,bar.position+results.height/Math.max(1,results.contentHeight))
                    else if(event.key===Qt.Key_Home)bar.position=0
                    else if(event.key===Qt.Key_End)bar.position=1-bar.size
                    else {event.accepted=false;return}
                    event.accepted=true
                }
                ScrollBar.vertical:UiScrollBar {stepSize:40/Math.max(40,results.contentHeight)}
                header:Item {height:dialog.picking && dialog.vm.choicesLoading ? (results.count>0 ? 28 : 24) : 0
                    UiBusyIndicator {width:24;height:24;visible:dialog.picking && !!dialog.vm.choicesLoading;running:visible}
                }
                T {id:emptyText;width:results.width;height:font.pixelSize*cssLineHeight*lineCount;visible:results.count===0 && !(dialog.picking && dialog.vm.choicesLoading);text:dialog.picking ? Theme.t("Плейлистов пока нет. Создай первый здесь.") : dialog.emptyHint;font.pixelSize:dialog.picking ? 16 : 12;color:dialog.picking ? Theme.text : Theme.muted;wrapMode:Text.WordWrap;elide:Text.ElideNone;cssLineHeight:dialog.picking ? 19/16 : 1.6}
                delegate:Item {
                    id:row
                    required property var track
                    required property int index
                    readonly property bool added:(dialog.vm.choicesAdded || []).includes(track.id)
                    width:results.width-(results.contentHeight>results.height ? 6 : 0)
                    height:dialog.picking ? 63 : track.image ? 60 : 55
                    function reveal(){results.positionViewAtIndex(index,ListView.Contain)}
                    ItemDelegate {id:choice;anchors.fill:parent;visible:dialog.picking;padding:12;enabled:!dialog.vm.choicesBusy;opacity:enabled ? 1 : .35;layer.enabled:!enabled
                        Accessible.name:row.track.title+" — "+row.track.subtitle
                        onActiveFocusChanged:if(activeFocus)row.reveal()
                        background:Rectangle {radius:10;color:choice.hovered ? Qt.rgba(1,1,1,8/255) : "transparent"
                            Rectangle {anchors.fill:parent;anchors.margins:2;radius:8;color:"transparent";border.width:2;border.color:Theme.accent;visible:choice.visualFocus}
                        }
                        contentItem:RowLayout {spacing:12
                            IconLabel {Layout.preferredWidth:22;Layout.preferredHeight:22;icon.source:"qrc:/icons/queue.svg";icon.width:22;icon.height:22;icon.color:Theme.text}
                            ColumnLayout {Layout.fillWidth:true;spacing:4
                                T {Layout.fillWidth:true;Layout.preferredHeight:19;text:row.track.title;font.pixelSize:16;font.weight:Font.Bold}
                                Label {Layout.fillWidth:true;Layout.preferredHeight:16;text:row.track.subtitle;font.family:Theme.fontFamily;font.pointSize:10;color:Theme.muted;elide:Text.ElideRight;textFormat:Text.PlainText}
                            }
                        }
                        onClicked:dialog.chooseRequested(row.track.key)
                    }
                    RowLayout {anchors.fill:parent;anchors.topMargin:9;anchors.bottomMargin:9;spacing:12;visible:!dialog.picking
                        Cover {Layout.preferredWidth:42;Layout.preferredHeight:42;radius:7;visible:!!row.track.image;imageKey:row.track.image || "";pixelSize:64;color:"transparent";placeholderGlyph:"queue";placeholderSize:28;placeholderColor:Theme.text}
                        IconLabel {visible:!row.track.image;Layout.preferredWidth:28;Layout.preferredHeight:28;icon.source:"qrc:/icons/queue.svg";icon.width:28;icon.height:28;icon.color:Theme.text}
                        ColumnLayout {Layout.fillWidth:true;spacing:4
                            T {Layout.fillWidth:true;Layout.preferredHeight:19;text:row.track.title;font.pixelSize:16;font.weight:Font.Bold}
                            T {Layout.fillWidth:true;Layout.preferredHeight:14;text:row.track.subtitle;font.pixelSize:12;color:Theme.muted}
                        }
                        IconButton {glyph:row.added ? "check" : "plus";iconSize:20;text:(row.added ? Theme.t("Добавлен: ") : Theme.t("Добавить: "))+row.track.title;enabled:!dialog.vm.choicesBusy && !row.added;onActiveFocusChanged:if(activeFocus)row.reveal();onClicked:dialog.chooseRequested(row.track.key)}
                    }
                }
            }
            UiButton {text:Theme.t("Ещё плейлисты");Layout.topMargin:18;Layout.preferredHeight:37;visible:dialog.picking && !!dialog.vm.choicesMore;enabled:!dialog.vm.choicesLoading && !dialog.vm.choicesBusy;onClicked:backend.command("playlist-list",{more:true})}
            T {Layout.fillWidth:true;Layout.topMargin:dialog.vm.choicesMore ? 0 : 18;Layout.preferredHeight:font.pixelSize*cssLineHeight*lineCount;visible:dialog.picking;text:Theme.t("Добавление доступно в свои плейлисты. Общие и сохранённые подборки YouTube проверяет отдельно.");font.pixelSize:12;color:Theme.muted;wrapMode:Text.WordWrap;elide:Text.ElideNone;cssLineHeight:1.6}
            RowLayout {Layout.fillWidth:true;Layout.topMargin:14;visible:!dialog.picking;spacing:10
                T {Layout.fillWidth:true;text:(dialog.vm.choicesAdded || []).length ? Theme.t("Добавлено треков: ")+dialog.vm.choicesAdded.length : "";font.pixelSize:12;color:Theme.muted;cssLineHeight:1.6}
                UiButton {text:Theme.t("Готово");Layout.preferredHeight:38;primary:true;enabled:!dialog.vm.choicesBusy;onClicked:dialog.close()}
            }
        }
    }
}

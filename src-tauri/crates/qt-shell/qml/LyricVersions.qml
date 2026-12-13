import Neisora 1.0
import QtQuick
import QtQuick.Controls
import QtQuick.Controls.impl
import QtQuick.Layouts
UiDialog {
    id:dialog
    initialFocusItem:closeButton
    required property var app
    property var vm:backend.state
    property var preview:vm.lyricPreview || ({})
    readonly property var previewing:vm.lyricPreviewing ?? null
    property bool saving:!!vm.lyricChoiceBusy
    maximumWidth:620
    closePolicy:saving ? Popup.NoAutoClose : Popup.CloseOnEscape
    onOpened:{scroll.contentY=0;query.text="";backend.command("lyric-versions")}
    function search(){if(!saving && !vm.lyricVersionsLoading)backend.command("lyric-versions",{query:query.text.trim()})}
    contentItem:DialogScroll {
        id:scroll
        implicitHeight:Math.min(form.implicitHeight+contentPadding*2,dialog.maximumContentHeight)
        contentHeight:form.implicitHeight+contentPadding*2
        ColumnLayout {
            id:form;width:scroll.availableContentWidth;spacing:0
            RowLayout {Layout.fillWidth:true;spacing:14
                ColumnLayout {Layout.fillWidth:true;spacing:10
                    T {text:(dialog.vm.lyrics?.source || Theme.t("ТЕКСТ ПЕСНИ"))+
                        (dialog.vm.lyricSelected ? Theme.t(" · Твой выбор") : "")+
                        (dialog.vm.lyrics?.source && !dialog.vm.lyrics.synced ? Theme.t(" · Текст без таймкодов") :
                        dialog.vm.lyrics?.lines?.some(line=>line.words?.length) ? Theme.t(" · По словам") : "");font.pixelSize:9;font.weight:Theme.cssWeight(600);font.letterSpacing:2.1;color:Theme.eyebrowColor}
                    T {Layout.fillWidth:true;text:Theme.t("Выбрать версию");font.pixelSize:23;font.weight:Font.Bold;wrapMode:Text.WordWrap;elide:Text.ElideNone}
                }
                IconButton {id:closeButton;Layout.alignment:Qt.AlignTop;glyph:"close";text:Theme.t("Закрыть выбор текста");enabled:!dialog.saving;onClicked:dialog.close()}
            }
            T {Layout.fillWidth:true;Layout.topMargin:18;Layout.preferredHeight:font.pixelSize*cssLineHeight*lineCount;text:dialog.app.current.title || "";font.pixelSize:14;wrapMode:Text.Wrap;elide:Text.ElideNone;cssLineHeight:1.6}
            T {Layout.fillWidth:true;Layout.topMargin:10;Layout.bottomMargin:16;Layout.preferredHeight:font.pixelSize*cssLineHeight*lineCount;text:Theme.t("Сверь исполнителя, длительность и начало текста. Выбор сохранится для этого трека.");font.pixelSize:12;color:Theme.muted;wrapMode:Text.WordWrap;elide:Text.ElideNone;cssLineHeight:1.7}
            RowLayout {Layout.fillWidth:true;Layout.preferredHeight:41;Layout.bottomMargin:16;spacing:8
                UiTextField {id:query;Layout.fillWidth:true;Layout.preferredHeight:41;leftPadding:12;rightPadding:12;placeholderText:Theme.t("Другое название или исполнитель");Accessible.name:Theme.t("Поиск версии текста");maximumLength:200;enabled:!dialog.saving;onAccepted:dialog.search()
                    background:Rectangle {radius:10;color:Theme.background;border.width:1;border.color:Theme.line}
                }
                UiButton {id:searchButton;text:Theme.t("Найти версии текста");Layout.preferredWidth:53;Layout.preferredHeight:41;display:AbstractButton.IconOnly;icon.source:"qrc:/icons/search.svg";icon.width:17;icon.height:17;enabled:!dialog.saving && !dialog.vm.lyricVersionsLoading;onClicked:dialog.search()
                    contentItem:Item {
                        implicitWidth:17;implicitHeight:17
                        IconLabel {anchors.centerIn:parent;visible:!dialog.vm.lyricVersionsLoading;icon:searchButton.icon;display:AbstractButton.IconOnly}
                        UiBusyIndicator {anchors.centerIn:parent;width:17;height:17;visible:!!dialog.vm.lyricVersionsLoading;running:visible;palette.dark:searchButton.palette.buttonText}
                    }
                }
            }
            T {Layout.fillWidth:true;Layout.preferredHeight:font.pixelSize*cssLineHeight*lineCount;text:Theme.t(dialog.vm.lyricVersionsError) || "";visible:text.length>0;font.pixelSize:12;color:"#ffaaaa";wrapMode:Text.WordWrap;elide:Text.ElideNone;cssLineHeight:1.6}
            ListView {
                id:results;Layout.fillWidth:true;Layout.preferredHeight:Math.min(260,Math.max(70,contentHeight));clip:true;reuseItems:true;spacing:3
                model:dialog.vm.lyricVersions || []
                footer:Item {height:results.count>0 ? 3 : 0}
                ScrollBar.vertical:UiScrollBar {}
                delegate:ItemDelegate {
                    id:result
                    required property var modelData
                    required property int index
                    width:results.width-(results.contentHeight>results.height ? 6 : 0);height:77;padding:13
                    enabled:!dialog.saving && !dialog.vm.lyricVersionsLoading && dialog.previewing===null
                    opacity:enabled ? 1 : .35
                    Accessible.name:Theme.t("Посмотреть текст: ")+modelData.title+" — "+modelData.artist
                    onActiveFocusChanged:if(activeFocus){results.currentIndex=index;results.positionViewAtIndex(index,ListView.Contain)}
                    background:Rectangle {radius:10;color:result.hovered || dialog.preview.record && dialog.preview.record.id===result.modelData.id ? Theme.background : "transparent";border.width:1;border.color:result.hovered || dialog.preview.record && dialog.preview.record.id===result.modelData.id ? Theme.line : "transparent"
                        Rectangle {anchors.fill:parent;anchors.margins:2;radius:8;color:"transparent";border.width:2;border.color:Theme.accent;visible:result.visualFocus}
                    }
                    contentItem:RowLayout {spacing:12
                        ColumnLayout {Layout.fillWidth:true;spacing:5
                            T {Layout.fillWidth:true;Layout.preferredHeight:15;text:result.modelData.title;font.pixelSize:13;font.weight:Font.Bold}
                            T {Layout.fillWidth:true;Layout.preferredHeight:13;text:result.modelData.artist+(result.modelData.album ? " · "+result.modelData.album : "");font.pixelSize:11;color:Theme.muted}
                            T {Layout.fillWidth:true;Layout.preferredHeight:13;text:dialog.app.time(result.modelData.duration)+" · "+(result.modelData.wordTimed ? Theme.t("По словам") : result.modelData.synced ? Theme.t("По строкам") : Theme.t("Без синхронизации"));font.pixelSize:11;color:Theme.muted}
                        }
                        IconLabel {visible:dialog.vm.lyricSelected===result.modelData.id;Layout.preferredWidth:18;Layout.preferredHeight:18;icon.source:"qrc:/icons/check.svg";icon.width:18;icon.height:18;icon.color:Theme.accent}
                        UiBusyIndicator {Layout.preferredWidth:18;Layout.preferredHeight:18;visible:dialog.previewing===result.modelData.id && dialog.vm.lyricSelected!==result.modelData.id;running:visible}
                    }
                    onClicked:backend.command("lyric-preview",{id:modelData.id})
                }
                T {width:parent.width;y:10;text:dialog.vm.lyricVersionsLoading ? Theme.t("Ищем версии…") : Theme.t(dialog.vm.lyricVersionsStatus) || Theme.t("Версии не найдены. Попробуй другое название или исполнителя.");visible:results.count===0;font.pixelSize:12;color:Theme.muted;wrapMode:Text.WordWrap;elide:Text.ElideNone;cssLineHeight:1.7}
            }
            ColumnLayout {Layout.fillWidth:true;Layout.topMargin:12;visible:!!dialog.preview.lyrics;spacing:0
                Rectangle {Layout.fillWidth:true;Layout.preferredHeight:1;color:Theme.line}
                T {Layout.fillWidth:true;Layout.topMargin:10;Layout.preferredHeight:font.pixelSize*cssLineHeight*lineCount;cssLineHeight:1.7;text:dialog.preview.record && dialog.preview.record.wordTimed ? Theme.t("С таймкодами слов") : dialog.preview.lyrics && dialog.preview.lyrics.synced ? Theme.t("С таймкодами строк") : Theme.t("Без таймкодов");font.pixelSize:12;color:Theme.muted}
                UiScrollView {id:previewScroll;Layout.fillWidth:true;Layout.topMargin:12;Layout.preferredHeight:Math.min(180,lyricText.implicitHeight);contentWidth:availableWidth
                    PlainText {id:lyricText;width:Math.max(0,previewScroll.availableWidth-previewScroll.effectiveScrollBarWidth);cssLineHeight:1.8;text:dialog.preview.lyrics ? dialog.preview.lyrics.plain || dialog.preview.lyrics.lines.map(line=>line.text).join("\n") : "";color:Theme.text;font.family:Theme.fontFamily;font.pixelSize:13}
                }
            }
            Item {id:footer;Layout.fillWidth:true;Layout.topMargin:22
                readonly property bool wrapped:automatic.implicitWidth+10+apply.implicitWidth>width
                implicitHeight:wrapped ? automatic.height+10+apply.height : apply.height
                UiButton {id:automatic;text:Theme.t("Автоматический подбор");height:footer.wrapped ? 37 : apply.height;enabled:!dialog.saving && !!dialog.vm.lyricSelected;onClicked:backend.command("lyric-reset")}
                UiButton {id:apply;x:footer.wrapped ? 0 : parent.width-width;y:footer.wrapped ? automatic.height+10 : 0;height:dialog.saving ? 40 : 38;text:Theme.t("Использовать");primary:true;enabled:!dialog.saving && !!dialog.preview.lyrics;onClicked:backend.command("lyric-select",{id:dialog.preview.record.id})
                    contentItem:RowLayout {spacing:9
                        UiBusyIndicator {Layout.preferredWidth:16;Layout.preferredHeight:16;visible:dialog.saving;running:visible;palette.dark:apply.palette.buttonText}
                        Label {text:apply.text;font:apply.font;color:Theme.accentText}
                    }
                }
            }
        }
    }
}

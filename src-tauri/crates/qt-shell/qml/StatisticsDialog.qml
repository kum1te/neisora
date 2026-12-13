import Neisora 1.0
import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

UiDialog {
    id:panel
    maximumWidth:820
    initialFocusItem:closeButton
    property int days:7
    property bool confirmClear:false
    readonly property bool collecting:!!backend.state.statsEnabled
    readonly property var totals:backend.state.statistics || ({})
    readonly property bool narrow:width<615
    readonly property var bars:{
        let list=Array(totals.bins || 7).fill(0)
        for(const row of totals.chart || [])list[Number(row.label)]=row.seconds
        return list
    }
    readonly property real peak:Math.max(1,...bars)
    function command(operation){backend.command("statistics",{operation:operation,days:days})}
    function duration(v){
        const seconds=Math.floor(v || 0)
        return seconds<60 ? seconds+Theme.t(" с") : (seconds>=3600 ? Math.floor(seconds/3600)+Theme.t(" ч ") : "")+Math.floor(seconds%3600/60)+Theme.t(" мин")
    }
    onAboutToShow:{confirmClear=false;scroll.contentY=0;command("show")}
    onClosed:command("hide")
    component Metric:ColumnLayout {
        required property string label
        required property string amount
        id:metric
        Layout.fillWidth:true;Layout.minimumWidth:0;Layout.preferredWidth:1;spacing:5
        T {text:metric.label;Layout.fillWidth:true;color:Theme.muted;font.pixelSize:11;fontSizeMode:Text.HorizontalFit;minimumPixelSize:9}
        T {text:metric.amount;Layout.fillWidth:true;font.pixelSize:panel.narrow ? 22 : 28;font.weight:Font.DemiBold;fontSizeMode:Text.HorizontalFit;minimumPixelSize:13}
    }
    component Ranking:ColumnLayout {
        id:rank
        required property string heading
        required property var rows
        spacing:12;Layout.fillWidth:true;Layout.preferredWidth:1;Layout.alignment:Qt.AlignTop
        T {text:rank.heading;font.weight:Font.DemiBold;font.pixelSize:16;Layout.fillWidth:true}
        T {text:Theme.t("Пока нет данных");visible:!rank.rows.length;font.pixelSize:12;color:Theme.muted}
        Repeater {
            model:rank.rows
            ColumnLayout {
                required property var modelData
                id:entry
                spacing:6;Layout.fillWidth:true
                RowLayout {
                    Layout.fillWidth:true
                    T {text:entry.modelData.label;Layout.fillWidth:true;Layout.minimumWidth:0;font.pixelSize:12}
                    T {text:panel.duration(entry.modelData.seconds);font.pixelSize:10;color:Theme.muted}
                }
                Rectangle {Layout.fillWidth:true;height:3;radius:2;color:Theme.line
                    Rectangle {height:3;radius:2;width:parent.width*entry.modelData.seconds/Math.max(1,rank.rows[0]?.seconds || 0);color:Theme.accent}
                }
            }
        }
    }
    contentItem:DialogScroll {
        id:scroll
        implicitHeight:Math.min(form.implicitHeight+contentPadding*2,panel.maximumContentHeight)
        contentHeight:form.implicitHeight+contentPadding*2
        ColumnLayout {
            id:form;width:scroll.availableContentWidth;spacing:19
            RowLayout {
                Layout.fillWidth:true
                T {text:Theme.t("Статистика");font.pixelSize:24;font.weight:Font.Bold;Layout.fillWidth:true}
                IconButton {id:closeButton;glyph:"close";text:Theme.t("Закрыть статистику");onClicked:panel.close()}
            }
            T {visible:!!backend.state.statsError;text:Theme.t("Не удалось обновить статистику");color:"#ffaaaa";Layout.fillWidth:true}
            Flow {
                Layout.fillWidth:true;spacing:7;visible:panel.collecting
                Repeater {
                    model:[1,7,30,365]
                    UiButton {
                        required property int index
                        required property int modelData
                        text:[Theme.t("Сегодня"),Theme.t("7 дней"),Theme.t("30 дней"),Theme.t("Год")][index]
                        primary:modelData===panel.days;implicitHeight:32;leftPadding:12;rightPadding:12
                        onClicked:{panel.days=modelData;panel.command("show")}
                    }
                }
            }
            Rectangle {
                visible:panel.collecting
                Layout.fillWidth:true;implicitHeight:summary.implicitHeight+36
                color:Qt.alpha(Theme.accent,.052);border.color:Qt.alpha(Theme.accent,.12);radius:16
                ColumnLayout {
                    id:summary;anchors.centerIn:parent;width:parent.width-36;spacing:12
                    RowLayout {
                        Layout.fillWidth:true
                        Metric {label:Theme.t("Время");amount:panel.duration(panel.totals.seconds)}
                        Metric {label:Theme.t("Треки");amount:String(panel.totals.tracks || 0)}
                        Metric {label:Theme.t("Прослушивания");amount:String(panel.totals.plays || 0)}
                    }
                    RowLayout {
                        Layout.fillWidth:true;Layout.preferredHeight:94;spacing:panel.narrow ? 3 : 6
                        Repeater {
                            model:panel.bars
                            Rectangle {
                                required property real modelData
                                Layout.fillWidth:true;Layout.preferredWidth:1
                                Layout.alignment:Qt.AlignBottom
                                implicitHeight:Math.max(3,92*modelData/panel.peak);radius:Math.min(width/3,5)
                                color:modelData ? Qt.alpha(Theme.accent,.43+.57*modelData/panel.peak) : Theme.line
                                HoverHandler {id:barHover}
                                ToolTip.visible:barHover.hovered;ToolTip.text:panel.duration(modelData)
                            }
                        }
                    }
                    RowLayout {
                        Layout.fillWidth:true
                        T {text:panel.days===1 ? "00:00" : panel.days===365 ? Theme.t("Год назад") : panel.days===7 ? Theme.t("6 дней назад") : Theme.t("29 дней назад");color:Theme.muted;font.pixelSize:10}
                        Item {Layout.fillWidth:true}
                        T {text:panel.days===1 ? "23:00" : Theme.t("Сегодня");color:Theme.muted;font.pixelSize:10}
                    }
                }
            }
            GridLayout {
                visible:panel.collecting && panel.totals.seconds>0
                Layout.fillWidth:true;columns:panel.narrow ? 1 : 3;columnSpacing:28;rowSpacing:21
                Ranking {heading:Theme.t("Исполнители");rows:panel.totals.artists || []}
                Ranking {heading:Theme.t("Треки");rows:panel.totals.favorites || []}
                Ranking {heading:Theme.t("Жанры");rows:panel.totals.genres || []}
            }
            T {
                Layout.fillWidth:true;wrapMode:Text.WordWrap;elide:Text.ElideNone;cssLineHeight:1.55;font.pixelSize:12;color:Theme.muted
                text:panel.collecting ? Theme.t("Рейтинг по времени. Прослушивание засчитывается через 30 секунд или после половины короткого трека. Учитываются только известные жанры.") :
                    Theme.t("Сохранять время и названия треков в этом профиле на компьютере? Для жанров используем теги файлов и поиск публичных треков по названию и исполнителю в Deezer. Данные не отправляются в историю YouTube.")
            }
            Flow {
                Layout.fillWidth:true;spacing:8
                UiButton {text:panel.collecting ? Theme.t("Приостановить учёт") : Theme.t("Включить статистику");primary:!panel.collecting;onClicked:{panel.confirmClear=false;panel.command(panel.collecting ? "disable" : "enable")}}
                UiButton {text:panel.confirmClear ? Theme.t("Удалить навсегда") : Theme.t("Очистить статистику");destructive:panel.confirmClear;onClicked:{if(panel.confirmClear)panel.command("clear");panel.confirmClear=!panel.confirmClear}}
                UiButton {visible:panel.confirmClear;text:Theme.t("Отмена");onClicked:panel.confirmClear=false}
            }
        }
    }
}

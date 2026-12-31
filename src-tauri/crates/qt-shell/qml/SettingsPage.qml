import Neisora 1.0
import QtQuick
import QtQuick.Controls
import QtQuick.Controls.impl
import QtQuick.Layouts

ScrollView {
    id: page
    required property var app
    readonly property bool routeActive:app.settingsOpen
    property var vm: backend.state
    readonly property bool modalOpen:appearance.modalOpen
    property bool importExpanded:false
    property bool keyboardExpanded:false
    ScrollBar.horizontal.policy:ScrollBar.AlwaysOff
    readonly property var diagnosticEvents:vm.diagnosticEvents || []
    readonly property string diagnosticSummary:{
        try {
            const report=JSON.parse(vm.diagnostics || "{}")
            const failure=report.multiListening?.lastFailure || report.runtimeLog?.previousRun?.slice().reverse().find(e=>e.subsystem==="multi_listening" && e.event?.outcome==="failed")?.event
            if(failure)return "MultiListening: "+failure.stage+" — "+(failure.detail?.fault || "unknown")+
                (failure.detail?.osCode ? " ("+failure.detail.osCode+")" : "")+"."
        }catch(e){}
        let last=null
        for(let event of diagnosticEvents)if(event.outcome==="failed")last=event
        if(!last)return Theme.t("Сбоев воспроизведения в журнале этой сессии нет.")
        const stages={search:Theme.t("Поиск музыки"),browse:Theme.t("Загрузка музыки"),login:Theme.t("Аккаунт"),listening:Theme.t("Учёт прослушиваний"),queue:Theme.t("Очередь"),resolve:Theme.t("получение аудиопотока"),open_audio:Theme.t("открытие аудио"),playback:Theme.t("воспроизведение"),recovery:Theme.t("восстановление потока"),control:Theme.t("управление плеером")}
        const codes={network:Theme.t("Ошибка сети"),rate_limit:Theme.t("YouTube временно ограничил запросы."),timeout:Theme.t("истекло время ожидания"),access_denied:Theme.t("сервис отказал в доступе"),unavailable:Theme.t("аудио недоступно"),component:Theme.t("проблема компонента"),unknown:Theme.t("причина не определена")}
        return Theme.t("Последний сбой: ")+(stages[last.stage] || Theme.t("работа плеера"))+" — "+(codes[last.code] || Theme.t("причина не определена"))+"."
    }
    property var listening: vm.listening || ({enabled:false,state:"waiting"})
    property var sleep: vm.sleep || ({mode:"off"})
    ScrollBar.vertical:UiScrollBar {parent:page.parent;x:page.x+page.width+page.app.scrollbarOffset;y:page.y;height:page.height;width:6;visible:page.visible && !page.app.queueOverlay && size<1}
    onRouteActiveChanged:if(routeActive){
        importExpanded=false;keyboardExpanded=false;diagnosticPreview.visible=false
        Qt.callLater(function(){page.contentItem.contentY=0})
    }
    clip: true
    contentWidth: availableWidth
    ColumnLayout {
        width: Math.min(900,page.availableWidth); x: (page.availableWidth-width)/2; spacing: 24
        Item {Layout.fillWidth:true;Layout.preferredHeight:settingsHeading.implicitHeight+page.app.contentTop;Layout.bottomMargin:8
        ColumnLayout {id:settingsHeading;width:parent.width;y:page.app.contentTop;spacing:10
            T {text:Theme.t("ТВОЯ NEISORA");color:Theme.eyebrowColor;font.pixelSize:9;font.weight:Font.DemiBold;font.letterSpacing:2.1}
            T {text:Theme.t("Настройки");cssLineHeight:1.2;Layout.preferredHeight:38.4;font.pixelSize:32;font.weight:Theme.cssWeight(630);font.letterSpacing:-1.2}
            T {text:Theme.t("Аккаунт, локальная музыка и оформление.");font.pixelSize:13;cssLineHeight:15/13;Layout.preferredHeight:15;color:Theme.muted;Layout.topMargin:3}
        }
        }
        RowLayout {
            Layout.fillWidth:true;spacing:8
            T {text:Theme.t("Язык");font.pixelSize:15;Layout.fillWidth:true}
            UiButton {text:"Русский";primary:!Theme.english;implicitHeight:34;onClicked:backend.command("language",{code:"ru"})}
            UiButton {objectName:"englishLanguage";text:"English";primary:Theme.english;implicitHeight:34;onClicked:backend.command("language",{code:"en"})}
        }
        Section {
            heading:Theme.t("Аккаунт");description:Theme.t("Твои подборки, медиатека и миксы YouTube Music.");glyph:"user-round";badge:page.vm.authenticated ? Theme.t("Вход сохранён") : Theme.t("Не подключён")
            Flow {Layout.fillWidth:true;spacing:12
                UiButton {text:page.vm.authenticated ? Theme.t("Обновить вход") : Theme.t("Войти через Google");primary:true;icon.source:"qrc:/icons/log-in.svg";enabled:!page.vm.accountBusy;onClicked:backend.command("login",{browser:"native-login"})}
                UiButton {text:Theme.t("Отключить аккаунт");icon.source:"qrc:/icons/log-out.svg";icon.width:15;icon.height:15;visible:!!page.vm.authenticated;enabled:!page.vm.accountBusy;onClicked:backend.command("logout")}
                UiButton {text:Theme.t("Отменить");visible:!!page.vm.accountBusy;onClicked:backend.command("cancel-login")}
            }
            Rectangle {visible:Qt.platform.os==="linux";Layout.fillWidth:true;Layout.topMargin:7;height:1;color:Theme.line}
            DisclosureButton {visible:Qt.platform.os==="linux";text:Theme.t("Подключить вход из браузера");textColor:Theme.muted;Layout.topMargin:3;expanded:page.importExpanded;onClicked:page.importExpanded=!page.importExpanded}
            ColumnLayout {Layout.fillWidth:true;visible:Qt.platform.os==="linux" && page.importExpanded;spacing:14
                T {Layout.fillWidth:true;text:Theme.t("Сначала войди в YouTube Music в браузере, затем выбери его здесь.");font.pixelSize:11;color:Theme.muted;wrapMode:Text.WordWrap;elide:Text.ElideNone}
                Flow {Layout.fillWidth:true;spacing:8
                    Repeater {model:[{id:"firefox",name:"Firefox"},{id:"chrome",name:"Chrome"},{id:"chromium",name:"Chromium"},{id:"brave",name:"Brave"},{id:"vivaldi",name:"Vivaldi"}]
                        UiButton {required property var modelData;text:modelData.name;enabled:!page.vm.accountBusy;onClicked:backend.command("login",{browser:modelData.id})}
                    }
                }
            }
            T {Layout.fillWidth:true;text:Theme.t(page.vm.accountStatus) || Theme.t("Сессия хранится на этом компьютере. Пароль вводится на странице Google.");font.pixelSize:10;color:Theme.muted;wrapMode:Text.WordWrap;elide:Text.ElideNone;cssLineHeight:1.7;Layout.topMargin:8}
            Rectangle {Layout.fillWidth:true;height:1;color:Theme.line;Layout.topMargin:6}
            RowLayout {Layout.fillWidth:true;Layout.topMargin:4;spacing:24
                ColumnLayout {Layout.fillWidth:true;spacing:6
                    T {Layout.fillWidth:true;text:Theme.t("Учитывать прослушивания в YouTube Music");font.pixelSize:13;font.weight:Font.Medium;wrapMode:Text.WordWrap;cssLineHeight:19/13}
                    T {Layout.fillWidth:true;text:Theme.t("Отправлять фактически прослушанные отрезки в свой аккаунт для истории и рекомендаций. Локальные файлы не отправляются.");font.pixelSize:12;color:Theme.muted;wrapMode:Text.WordWrap;elide:Text.ElideNone;cssLineHeight:1.8}
                }
                UiSwitch {text:Theme.t("Учитывать прослушивания в YouTube Music");checked:page.listening.enabled;enabled:!!page.vm.listening && !page.vm.listeningBusy
                    onToggled:{backend.command("listening-sync",{enabled:checked});checked=Qt.binding(function(){return page.listening.enabled})}
                }
            }
            T {Layout.fillWidth:true;Layout.topMargin:-6;visible:!!Theme.t(page.vm.listeningError) || page.listening.enabled;text:Theme.t(page.vm.listeningError) || (!page.vm.authenticated ? Theme.t("Для синхронизации войди в аккаунт.") : page.listening.state==="unconfirmed" ? Theme.t("YouTube не подтвердил отчёт") : page.listening.state==="registered" ? Theme.t("YouTube принял старт без интервалов прослушивания.") : page.listening.state==="sent" ? Theme.t("Данные прослушивания отправлены в YouTube.") : page.listening.state==="unavailable" ? Theme.t("YouTube не предоставил данные для учёта этого трека.") : page.listening.state==="login" ? Theme.t("YouTube запрашивает повторный вход.") : page.listening.state==="limited" ? Theme.t("YouTube временно ограничил запросы.") : page.listening.state==="rejected" ? Theme.t("YouTube отклонил отчёт о прослушивании.") : page.listening.state==="failed" ? Theme.t("Не удалось передать данные. Проверь подключение.") : Theme.t("Ожидаем воспроизведения трека YouTube Music."));font.pixelSize:12;color:Theme.t(page.vm.listeningError) ? "#ffaaaa" : Theme.accent;wrapMode:Text.WordWrap;elide:Text.ElideNone;cssLineHeight:1.8}
            UiBusyButton {
                objectName:"checkListening"
                visible:!!page.vm.authenticated
                enabled:!busy && !!page.app.current.id && page.app.current.source!=="local" && !!page.vm.playbackGeneration
                busy:!!page.vm.historyChecking
                text:Theme.t("Проверить историю YouTube Music")
                icon.source:"qrc:/icons/refresh.svg"
                onClicked:backend.command("check-listening",{generation:page.vm.playbackGeneration})
            }
            T {
                Layout.fillWidth:true
                visible:!!page.vm.authenticated
                text:page.vm.historyCheck ? Theme.t(page.vm.historyCheck)+(page.vm.historyCount ? " "+Theme.t("Проверено записей")+" — "+page.vm.historyCount : "") : Theme.t("Проверь историю до и после смены трека. YouTube может обновить её с задержкой.")
                font.pixelSize:12;color:Theme.muted;wrapMode:Text.WordWrap;elide:Text.ElideNone;cssLineHeight:1.55
            }
        }
        Section {
            id:discordPane
            objectName:"discordSection"
            visible:!!page.vm.discord
            heading:"Discord Rich Presence"
            glyph:"link"
            description:Theme.t("Показывать трек, исполнителя и прогресс в профиле Discord. При паузе статус исчезает.")
            readonly property var config:page.vm.discord || ({id:"",enabled:false,local:false})
            readonly property bool valid:appId.acceptableInput && (appId.text.length<20 || appId.text<="18446744073709551615")
            function save(id,enabled,local) {
                backend.command("discord",{id:id,enabled:enabled,local:local})
            }
            RowLayout {
                Layout.fillWidth:true
                T {Layout.fillWidth:true;text:Theme.t("Показывать в Discord");wrapMode:Text.WordWrap}
                UiSwitch {
                    objectName:"discordEnabled"
                    text:Theme.t("Показывать в Discord")
                    enabled:discordPane.config.enabled || discordPane.config.id.length>0
                    checked:discordPane.config.enabled
                    onToggled:{
                        discordPane.save(discordPane.config.id,checked,discordPane.config.local)
                        checked=Qt.binding(function(){return discordPane.config.enabled})
                    }
                }
            }
            RowLayout {
                Layout.fillWidth:true
                visible:discordPane.config.enabled
                T {Layout.fillWidth:true;text:Theme.t("Включая локальные треки");wrapMode:Text.WordWrap}
                UiSwitch {
                    objectName:"discordLocal"
                    text:Theme.t("Включая локальные треки")
                    checked:discordPane.config.local
                    onToggled:{
                        discordPane.save(discordPane.config.id,true,checked)
                        checked=Qt.binding(function(){return discordPane.config.local})
                    }
                }
            }
            T {
                Layout.fillWidth:true
                font.pixelSize:12;wrapMode:Text.WordWrap;elide:Text.ElideNone
                color:page.vm.discordStatus==="live" && discordPane.config.enabled ? Theme.accent : Theme.muted
                text:page.vm.discordError ? Theme.t("Не удалось сохранить настройки Discord") :
                     appId.text.length && !discordPane.valid ? Theme.t("Проверь Application ID") :
                     !discordPane.config.enabled ? Theme.t("Статус выключен") :
                     page.vm.discordStatus==="live" ? Theme.t("Discord принял статус") :
                     page.vm.discordStatus==="waiting" ? Theme.t("Ожидание настольного клиента Discord") :
                     page.vm.discordStatus==="error" ? Theme.t("Нет ответа Discord. Проверь Application ID и настройки активности.") :
                     Theme.t("Ожидание воспроизведения")
            }
            DisclosureButton {
                id:rpcOptions;objectName:"discordOptions"
                text:"Application ID";textColor:Theme.muted
                onClicked:{expanded=!expanded;if(!expanded)appId.text=discordPane.config.id}
            }
            GridLayout {
                visible:rpcOptions.expanded
                Layout.fillWidth:true
                columns:page.app.mobile ? 1 : 2
                rowSpacing:10;columnSpacing:12
                UiTextField {
                    id:appId;objectName:"discordApplicationId"
                    Layout.fillWidth:true;Layout.minimumWidth:0
                    placeholderText:"Application ID"
                    Accessible.name:"Discord Application ID"
                    text:discordPane.config.id
                    inputMethodHints:Qt.ImhDigitsOnly
                    validator:RegularExpressionValidator {regularExpression:/[1-9][0-9]{16,19}/}
                    onAccepted:if(saveId.enabled)saveId.clicked()
                }
                UiButton {
                    id:saveId;objectName:"discordSave"
                    text:Theme.t("Сохранить ID")
                    enabled:discordPane.valid && appId.text!==discordPane.config.id
                    onClicked:discordPane.save(appId.text,discordPane.config.enabled,discordPane.config.local)
                }
            }
            Flow {
                visible:rpcOptions.expanded
                Layout.fillWidth:true;spacing:8
                UiButton {
                    text:Theme.t("Вернуть ID neisora")
                    visible:appId.text!==page.vm.discordDefaultId
                    onClicked:{
                        appId.text=page.vm.discordDefaultId
                        discordPane.save(appId.text,discordPane.config.enabled,discordPane.config.local)
                    }
                }
                UiButton {text:"Discord Developer Portal ↗";onClicked:Qt.openUrlExternally("https://discord.com/developers/applications")}
            }
        }
        Section {
            heading: Theme.t("Таймер сна");glyph:"moon"; description: page.sleep.mode === "track" ? Theme.t("После текущего трека") : page.sleep.deadlineMs ? Theme.t("До ") + new Date(page.sleep.deadlineMs).toLocaleTimeString(Qt.locale(Theme.english ? "en_US" : "ru_RU"),"hh:mm") : Theme.t("Остановить музыку через время или после трека")
            UiButton {text:Theme.t("Настроить таймер");onClicked:page.app.showSleepTimer()}
        }
        Section {
            heading:Theme.t("Аудиовыход");description:Theme.t("Куда воспроизводить музыку.");glyph:"headphones"
            AudioOutputsPane {Layout.fillWidth:true}
            UiButton {objectName:"equalizerButton";text:Theme.t("Настроить звук");enabled:!!page.vm.eqProfiles;onClicked:page.app.openEqualizer()}
        }
        Section {
            heading:Theme.t("Локальная музыка");description:Theme.t("Твои файлы — на своих местах. Папки сканируются вместе с подпапками.");glyph:"folder-open"
            Flow {Layout.fillWidth:true;spacing:10
                UiButton {text:Theme.t("Добавить папку");primary:true;icon.source:"qrc:/icons/folder-plus.svg";onClicked:page.app.addMusicFolder()}
                UiButton {text:Theme.t("Открыть коллекцию");onClicked:backend.command("local")}
                IconButton {glyph:"refresh";text:Theme.t("Пересканировать папки");visible:(page.vm.localFolders || []).length>0;enabled:!page.vm.localScanning;onClicked:backend.command("scan-local")}
            }
            Repeater {model:page.vm.localFolders || []
                Frame {required property var modelData;Layout.fillWidth:true;padding:14
                    background:Rectangle {radius:12;color:"transparent";border.width:1;border.color:Theme.line}
                    contentItem:RowLayout {spacing:13
                        IconLabel {width:19;height:19;icon.source:"qrc:/icons/folder-open.svg";icon.width:19;icon.height:19;icon.color:Theme.muted}
                        ColumnLayout {Layout.fillWidth:true;spacing:5
                            T {Layout.fillWidth:true;text:modelData.path.split("/").filter(n=>n.length).slice(-1)[0] || modelData.path;font.pixelSize:13;font.weight:Font.Medium}
                            T {Layout.fillWidth:true;text:modelData.path;font.pixelSize:11;color:Theme.muted;wrapMode:Text.WrapAnywhere}
                            T {Layout.fillWidth:true;visible:!modelData.available;text:Theme.t("Папка недоступна — проверь подключение диска");font.pixelSize:11;color:"#d8ae7e";wrapMode:Text.WordWrap}
                        }
                        IconButton {glyph:"close";text:Theme.t("Отключить папку ")+modelData.path;onClicked:backend.command("remove-folder",{id:modelData.id})}
                    }
                }
            }
            T {Layout.fillWidth:true;text:(page.vm.localScanning ? Theme.t("Обновляем индекс…") : (page.vm.localTotal || 0)+Theme.t(" треков в коллекции"))+Theme.t(". Файлы не копируются и не загружаются в сеть. Отключение папки сохраняет файлы на диске.");font.pixelSize:11;color:Theme.muted;wrapMode:Text.WordWrap;elide:Text.ElideNone;cssLineHeight:1.6}
        }
        Section {
            objectName:"appearanceSection";heading:Theme.t("Оформление");description:Theme.t("Выбери палитру или создай свою.");glyph:"palette"
            AppearancePane {id:appearance;compact:page.app.compact;mobile:page.app.mobile;routeActive:page.routeActive}
        }
        Section {
            objectName:"bansSection"
            heading:Theme.t("Банлист")
            description:Theme.t("Пропускать треки и их версии у того же исполнителя. Добавляй через меню трека или здесь.")
            glyph:"list-plus"
            RowLayout {
                Layout.fillWidth:true
                T {Layout.fillWidth:true;text:Theme.t("Пропускать треки")}
                UiSwitch {
                    objectName:"banToggle"
                    text:Theme.t("Пропускать треки")
                    checked:!!page.vm.bans?.enabled
                    onToggled:{
                        backend.command("enable-bans",{enabled:checked})
                        checked=Qt.binding(function(){return !!page.vm.bans?.enabled})
                    }
                }
            }
            UiButton {
                text:Theme.t("Добавить текущий трек")
                enabled:!!page.vm.current?.id && !page.vm.bans?.entries.some(e=>e.id===page.vm.current.id)
                onClicked:backend.command("ban-track",{key:"current",generation:page.vm.playbackGeneration})
            }
            Flow {
                Layout.fillWidth:true;spacing:8
                Repeater {
                    model:page.vm.current?.artists || []
                    UiButton {
                        required property string modelData
                        width:Math.min(implicitWidth,parent.width)
                        text:Theme.t("Пропускать артиста")+" · "+modelData
                        onClicked:backend.command("ban-artist",{key:"current",generation:page.vm.playbackGeneration,artist:modelData})
                    }
                }
            }
            ListView {
                Layout.fillWidth:true
                Layout.preferredHeight:Math.min(count*44,220)
                model:page.vm.bans?.entries || []
                clip:true
                ScrollBar.vertical:UiScrollBar {}
                delegate:RowLayout {
                    required property var modelData
                    height:44;width:ListView.view.width
                    T {Layout.fillWidth:true;Layout.minimumWidth:0;text:modelData.id.startsWith("artist:") ? Theme.t("Артист")+" · "+modelData.title : modelData.title+" · "+modelData.artist;elide:Text.ElideRight}
                    IconButton {glyph:"trash";text:Theme.t("Убрать из банлиста");onClicked:backend.command("unban-track",{id:modelData.id})}
                }
            }
        }
        Section {
            heading:Theme.t("Обновления");glyph:"refresh"
            description:Theme.t("Установка начинается только с твоего согласия.")
            UpdatesPane {
                objectName:"updatesPane"
                Layout.fillWidth:true
                onShowDetails:page.app.showUpdates()
            }
        }
        Section {
            objectName:"diagnosticsSection";heading: Theme.t("Диагностика");glyph:"activity"; description: Theme.t("Поможет разобраться, почему музыка не запускается или прерывается.")
            T {Layout.fillWidth:true;visible:!!page.vm.diagnostics;text:page.diagnosticSummary;font.pixelSize:12;wrapMode:Text.WordWrap;elide:Text.ElideNone;cssLineHeight:1.8}
            T { Layout.fillWidth:true; text:Theme.t("Состояние приложения и подробные этапы подключения. Полный журнал текущего и предыдущего запуска сохраняется автоматически. Его можно выгрузить в JSONL и приложить к сообщению об ошибке."); font.pixelSize:12;wrapMode:Text.WordWrap;elide:Text.ElideNone;cssLineHeight:1.8;color:Theme.muted }
            Flow {
                Layout.fillWidth:true;spacing:6
                UiButton {objectName:"exportRuntimeLogs";text:Theme.t("Сохранить полный журнал");onClicked:backend.command("export-logs")}
                UiButton {text:Theme.t("Сохранить JSON в Загрузки");enabled:!!page.vm.diagnostics;onClicked:backend.command("export-diagnostics")}
                UiButton { text:page.vm.diagnosticsCopied ? Theme.t("Скопировано") : Theme.t("Скопировать отчёт");icon.source:"qrc:/icons/copy.svg";icon.width:16;icon.height:16; enabled:!!page.vm.diagnostics; onClicked:backend.command("copy-diagnostics") }
                IconButton { glyph:"refresh"; text:Theme.t("Обновить отчёт"); onClicked:backend.command("diagnostics") }
                IconButton { glyph:"trash"; text:Theme.t("Очистить журнал");enabled:!!page.vm.diagnostics; onClicked:backend.command("clear-diagnostics") }
            }
            DisclosureButton {text:Theme.t("Посмотреть отчёт");expanded:diagnosticPreview.visible; onClicked:{backend.command("diagnostics");diagnosticPreview.visible=!diagnosticPreview.visible} }
            UiScrollView { id:diagnosticPreview; visible:false; Layout.fillWidth:true; Layout.preferredHeight:250;contentWidth:availableWidth;padding:14
                background:Rectangle {radius:12;color:Theme.background;border.width:1;border.color:Theme.line}
                PlainText {width:parent.width;text:page.vm.diagnostics || "";font.family:"monospace";font.pixelSize:11;cssLineHeight:1.7}
            }
        }
        DisclosureButton {Layout.topMargin:20;text:Theme.t("Горячие клавиши");expanded:page.keyboardExpanded;onClicked:page.keyboardExpanded=!page.keyboardExpanded}
        GridLayout {Layout.fillWidth:true;visible:page.keyboardExpanded;columns:2;columnSpacing:20;rowSpacing:12
            Repeater {model:[Theme.t("Пробел"),Theme.t("Пауза / воспроизведение"),"← / →",Theme.t("Перемотка на 5 секунд"),"R",Theme.t("Переключить повтор"),"M",Theme.t("Выключить / вернуть звук"),(Qt.platform.os==="osx" ? "⌘ K / ⌘ F" : "Ctrl+K / Ctrl+F"),Theme.t("Поиск музыки"),"Esc",Theme.t("Закрыть плеер, очередь или меню")]
                T {required property string modelData;required property int index;Layout.fillWidth:index%2===1;Layout.minimumWidth:index%2===0 ? 92 : 0;text:modelData;font.pixelSize:12;color:index%2===0 ? Theme.text : Theme.muted;wrapMode:Text.WordWrap;elide:Text.ElideNone}
            }
        }
        T {Layout.fillWidth:true;visible:page.keyboardExpanded;text:Qt.platform.os==="linux" ? Theme.t("Клавиши плеера не мешают вводу текста. Системные медиаклавиши работают и без фокуса окна.") : Theme.t("Клавиши плеера не мешают вводу текста.");font.pixelSize:12;color:Theme.muted;wrapMode:Text.WordWrap;elide:Text.ElideNone;cssLineHeight:1.7}
        Rectangle {Layout.fillWidth:true;Layout.topMargin:30;height:1;color:Theme.line}
        T {text:"neisora. "+(page.vm.version || "Qt preview");font.pixelSize:11;color:Theme.muted}
        Item {Layout.preferredHeight:24}

    }
    component Section: Pane {
        required property string heading
        property string description: ""
        property string glyph:"settings"
        property string badge:""
        id: section
        default property alias body: contents.data
        Layout.fillWidth:true;padding:page.app.mobile ? 21 : 29
        background: Rectangle { radius: 17; color: Theme.frosted ? Qt.alpha(Theme.surface,.62) : Theme.surface; border.width: 1; border.color: Theme.line }
        contentItem: ColumnLayout {
            id: contents
            spacing: 16
            GridLayout {Layout.fillWidth:true;columns:page.app.mobile ? 2 : 3;columnSpacing:page.app.mobile ? 12 : 15;rowSpacing:12;Layout.bottomMargin:9
                Rectangle {width:44;height:44;radius:13;color:Qt.alpha(Theme.accent,.09)
                    IconLabel {anchors.centerIn:parent;width:22;height:22;icon.source:"qrc:/icons/"+section.glyph+".svg";icon.width:22;icon.height:22;icon.color:Theme.accent}
                }
                ColumnLayout {Layout.fillWidth:true;spacing:7
                    T {Layout.fillWidth:true;text:section.heading;font.pixelSize:page.app.compact ? 18 : 20;font.weight:Font.DemiBold;font.letterSpacing:-.4;wrapMode:Text.WordWrap}
                    T {Layout.fillWidth:true;text:section.description;font.pixelSize:12;color:Theme.muted;wrapMode:Text.WordWrap;elide:Text.ElideNone;cssLineHeight:1.6}
                }
                RowLayout {visible:section.badge.length>0;Layout.row:page.app.mobile ? 1 : 0;Layout.column:page.app.mobile ? 1 : 2;spacing:6
                    IconLabel {visible:!!page.vm.authenticated;width:14;height:14;icon.source:"qrc:/icons/check.svg";icon.width:14;icon.height:14;icon.color:Theme.accent}
                    T {text:section.badge;font.pixelSize:11;color:page.vm.authenticated ? Theme.accent : Theme.muted}
                }
            }
        }
    }
}

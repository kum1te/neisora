import Neisora 1.0
import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

UiDialog {
    id:dialog
    maximumWidth:540
    initialFocusItem:nameField.visible ? nameField : closeButton
    property var model:backend.state.multi || ({role:"idle"})
    property int connectSeconds:0
    readonly property bool connecting:!!model.busy
    onConnectingChanged:connectSeconds=0
    readonly property var phases:({
        bind:Theme.t("Открываем сетевое соединение…"),
        relay:Theme.t("Связываемся с ретранслятором…"),
        relay_ready:Theme.t("Связываемся с ретранслятором…"),
        invitation:Theme.t("Проверяем приглашение…"),
        connect:Theme.t("Связываемся с ведущим…"),
        hello:Theme.t("Проверяем приглашение…"),
        welcome:Theme.t("Ожидаем ответ ведущего…"),
        local_queue:Theme.t("Сохраняем личную очередь…"),
        local_stop:Theme.t("Подготавливаем плеер…"),
        retry:Theme.t("Повторяем подключение…")
    })
    Timer {interval:1000;repeat:true;running:dialog.visible && dialog.connecting;onTriggered:dialog.connectSeconds++}
    property bool joining:false
    property bool advanced:false
    property bool upcomingOpen:false
    property string invitation:""
    readonly property bool host:model.role==="host"
    readonly property bool guest:model.role==="guest"
    readonly property bool active:host || guest
    function joinLink(link) {joining=true;invitation=link;open()}
    contentItem:DialogScroll {
        id:scroll
        implicitHeight:Math.min(dialog.maximumContentHeight,form.implicitHeight+contentPadding*2)
        contentHeight:form.implicitHeight+contentPadding*2
        ColumnLayout {
            id:form
            width:scroll.availableContentWidth
            spacing:20
            RowLayout {
                Layout.fillWidth:true;spacing:12
                ColumnLayout {
                    Layout.fillWidth:true;spacing:7
                    T {text:"MultiListening";font.pixelSize:24;font.weight:Font.DemiBold}
                    T {
                        Layout.fillWidth:true
                        text:dialog.host ? Theme.t("Комната открыта") : dialog.guest ? Theme.t("Ведущий: ")+(dialog.model.host || "…") : Theme.t("Слушайте музыку вместе")
                        font.pixelSize:12;color:Theme.muted;wrapMode:Text.WordWrap;elide:Text.ElideNone
                    }
                }
                IconButton {id:closeButton;Layout.alignment:Qt.AlignTop;glyph:"close";text:Theme.t("Закрыть");onClicked:dialog.close()}
            }
            ColumnLayout {
                visible:!dialog.active
                Layout.fillWidth:true;spacing:16
                RowLayout {
                    Layout.fillWidth:true;spacing:8
                    UiButton {objectName:"multiHostTab";Layout.fillWidth:true;Layout.preferredWidth:1;text:Theme.t("Создать комнату");primary:!dialog.joining;enabled:!dialog.model.busy;onClicked:dialog.joining=false}
                    UiButton {objectName:"multiJoinTab";Layout.fillWidth:true;Layout.preferredWidth:1;text:Theme.t("Присоединиться");primary:dialog.joining;enabled:!dialog.model.busy;onClicked:dialog.joining=true}
                }
                ColumnLayout {
                    Layout.fillWidth:true;spacing:8
                    T {text:Theme.t("Твоё имя");font.pixelSize:12;color:Theme.muted}
                    UiTextField {
                        id:nameField;objectName:"multiName"
                        Layout.fillWidth:true
                        maximumLength:32
                        placeholderText:Theme.t("Как тебя увидят участники")
                        text:backend.state.multi?.name || Theme.t("Слушатель")
                        enabled:!dialog.model.busy
                        Accessible.name:Theme.t("Твоё имя")
                    }
                }
                ColumnLayout {
                    visible:dialog.joining
                    Layout.fillWidth:true;spacing:8
                    T {text:Theme.t("Приглашение");font.pixelSize:12;color:Theme.muted}
                    ScrollView {
                        Layout.fillWidth:true;Layout.preferredHeight:92
                        clip:true
                        TextArea {
                            id:invite;objectName:"multiInvitation"
                            text:dialog.invitation
                            onTextChanged:if(text.length>8192)text=text.slice(0,8192)
                            wrapMode:TextEdit.WrapAnywhere
                            selectByMouse:true
                            color:Theme.text;placeholderTextColor:Theme.muted
                            selectionColor:Theme.accent;selectedTextColor:Theme.background
                            font.family:Theme.fontFamily;font.pixelSize:12
                            padding:12;placeholderText:Theme.t("Вставь приглашение от ведущего")
                            enabled:!dialog.model.busy
                            textFormat:TextEdit.PlainText
                            Accessible.name:Theme.t("Приглашение")
                            background:Rectangle {radius:9;color:Theme.background;border.color:invite.activeFocus ? Theme.accent : Theme.line}
                        }
                    }
                }
                T {
                    Layout.fillWidth:true
                    text:Theme.t("Ведущий выбирает треки и управляет воспроизведением. Музыка загружается отдельно у каждого слушателя.")
                    color:Theme.muted;font.pixelSize:12;cssLineHeight:1.55;wrapMode:Text.WordWrap;elide:Text.ElideNone
                }
                RowLayout {
                    Layout.fillWidth:true;spacing:16
                    ColumnLayout {
                        Layout.fillWidth:true;spacing:6
                        T {Layout.fillWidth:true;text:Theme.t("Разрешить ретрансляторы");font.pixelSize:13;wrapMode:Text.WordWrap;elide:Text.ElideNone}
                        T {
                            Layout.fillWidth:true
                            text:relayPermission.checked ? Theme.t("Сначала прямое соединение. Если не получится — через посредника. В альфе используются публичные тестовые серверы Number 0.") : Theme.t("Только прямое соединение, без серверов-посредников. В некоторых сетях NAT может помешать подключению.")
                            color:Theme.muted;font.pixelSize:12;wrapMode:Text.WordWrap;elide:Text.ElideNone
                        }
                    }
                    UiSwitch {
                        id:relayPermission;objectName:"multiAllowRelays"
                        checked:!!backend.state.multi?.allowRelays
                        text:Theme.t("Разрешить ретрансляторы")
                        enabled:!dialog.model.busy
                    }
                }
                UiButton {
                    objectName:"multiAdvanced"
                    visible:relayPermission.checked
                    text:Theme.t("Настройки соединения")
                    flat:true
                    enabled:!dialog.model.busy
                    onClicked:dialog.advanced=!dialog.advanced
                }
                ColumnLayout {
                    visible:dialog.advanced && relayPermission.checked
                    Layout.fillWidth:true;spacing:8
                    T {Layout.fillWidth:true;text:Theme.t("Свои ретрансляторы, по одному HTTPS-адресу в строке. Пустое поле — публичные тестовые серверы Number 0.");color:Theme.muted;font.pixelSize:12;wrapMode:Text.WordWrap;elide:Text.ElideNone}
                    ScrollView {
                        Layout.fillWidth:true;Layout.preferredHeight:78;clip:true
                        TextArea {
                            id:relays;objectName:"multiRelays"
                            text:backend.state.multi?.relays || ""
                            wrapMode:TextEdit.WrapAnywhere
                            selectByMouse:true;color:Theme.text
                            selectionColor:Theme.accent;selectedTextColor:Theme.background
                            font.family:Theme.fontFamily;font.pixelSize:12;padding:12
                            enabled:!dialog.model.busy;textFormat:TextEdit.PlainText
                            Accessible.name:Theme.t("Адреса ретрансляторов")
                            onTextChanged:if(text.length>2048)text=text.slice(0,2048)
                            background:Rectangle {radius:9;color:Theme.background;border.color:relays.activeFocus ? Theme.accent : Theme.line}
                        }
                    }
                }
            }
            T {
                Layout.fillWidth:true
                visible:dialog.connecting
                text:(dialog.phases[dialog.model.phase] || Theme.t("Подключаемся…"))+
                    (dialog.model.attempt ? "  ·  "+dialog.model.attempt+"/"+(dialog.model.attemptLimit || 2) : "")+
                    "  ·  "+dialog.connectSeconds+" "+Theme.t("с")
                font.pixelSize:12;color:Theme.accent;wrapMode:Text.WordWrap;elide:Text.ElideNone
            }
            ColumnLayout {
                visible:dialog.host
                Layout.fillWidth:true;spacing:12
                UiButton {
                    objectName:"multiCopy"
                    Layout.fillWidth:true
                    primary:true
                    icon.source:"qrc:/icons/link.svg"
                    text:backend.state.multiCopied ? Theme.t("Скопировано") : Theme.t("Скопировать приглашение")
                    onClicked:backend.command("multi-copy")
                }
                T {
                    Layout.fillWidth:true
                    text:dialog.model.allowRelays ? Theme.t("Отправь приглашение друзьям. Прямое соединение в приоритете, ретранслятор разрешён как запасной вариант.") : Theme.t("Комната открыта для прямого подключения. Ретрансляторы выключены.")
                    font.pixelSize:12;color:Theme.muted;wrapMode:Text.WordWrap;elide:Text.ElideNone;cssLineHeight:1.55
                }
            }
            ColumnLayout {
                visible:dialog.guest
                Layout.fillWidth:true;spacing:10
                T {
                    Layout.fillWidth:true
                    text:dialog.model.reconnecting ? Theme.t("Восстанавливаем соединение…") : dialog.model.connected ? (dialog.model.route==="direct" ? Theme.t("Прямое соединение") : Theme.t("Через ретранслятор"))+"  ·  "+(dialog.model.latency || 0)+" "+Theme.t("мс") : dialog.model.busy ? Theme.t("Подключаемся к комнате…") : Theme.t("Соединение закрыто")
                    color:dialog.model.connected ? Theme.accent : Theme.muted;font.pixelSize:13
                    wrapMode:Text.WordWrap;elide:Text.ElideNone
                }
                T {
                    Layout.fillWidth:true
                    text:dialog.model.suspended ? Theme.t("Таймер сна приостановил совместное прослушивание.") : Theme.t("Громкость и настройки звука остаются твоими.")
                    color:Theme.muted;font.pixelSize:12;wrapMode:Text.WordWrap;elide:Text.ElideNone
                }
            }
            ColumnLayout {
                visible:dialog.active
                Layout.fillWidth:true;spacing:12
                T {text:Theme.t("Слушатели")+" · "+(dialog.model.members?.length || 0)+"/8";font.pixelSize:13;font.weight:Font.Medium}
                T {visible:!dialog.model.members?.length;Layout.fillWidth:true;text:Theme.t("Пока никого нет. Включи музыку и поделись приглашением.");font.pixelSize:12;color:Theme.muted;wrapMode:Text.WordWrap;elide:Text.ElideNone}
                Repeater {
                    model:dialog.model.members || []
                    RowLayout {
                        required property var modelData
                        Layout.fillWidth:true;spacing:10
                        Rectangle {
                            implicitWidth:30;implicitHeight:30;radius:15;color:Qt.alpha(Theme.accent,.09)
                            T {anchors.centerIn:parent;text:modelData.name.slice(0,1).toUpperCase();font.pixelSize:12;color:Theme.accent}
                        }
                        T {Layout.fillWidth:true;text:modelData.name;font.pixelSize:13}
                        IconButton {
                            visible:dialog.host
                            glyph:"close";text:Theme.t("Отключить участника")
                            onClicked:backend.command("multi-remove",{id:modelData.id})
                        }
                    }
                }
            }
            ColumnLayout {
                visible:dialog.guest && (dialog.model.upcoming?.length || 0)>0
                Layout.fillWidth:true;spacing:12
                UiButton {
                    objectName:"multiUpcoming"
                    text:Theme.t("Далее у ведущего")+" · "+(dialog.model.upcoming?.length || 0)
                    flat:true
                    onClicked:dialog.upcomingOpen=!dialog.upcomingOpen
                }
                Repeater {
                    model:dialog.upcomingOpen ? (dialog.model.upcoming || []) : []
                    ColumnLayout {
                        required property var modelData
                        Layout.fillWidth:true;spacing:4
                        T {Layout.fillWidth:true;text:modelData.title;font.pixelSize:13}
                        T {Layout.fillWidth:true;text:modelData.artist;font.pixelSize:11;color:Theme.muted}
                    }
                }
            }
            Control {
                Layout.fillWidth:true
                visible:!!dialog.model.error
                padding:12
                implicitHeight:contentItem.implicitHeight+topPadding+bottomPadding
                background:Rectangle {radius:9;color:Qt.alpha("#ffaaaa",.06)}
                contentItem:T {text:Theme.t(dialog.model.error || "");font.pixelSize:12;color:"#ffb4b4";cssLineHeight:1.5;wrapMode:Text.WordWrap;elide:Text.ElideNone}
            }
            T {
                visible:!!dialog.model.error && !relayPermission.checked
                Layout.fillWidth:true
                text:Theme.t("Если прямое подключение недоступно, можно разрешить ретрансляторы на обоих устройствах, пересоздать комнату и отправить новое приглашение.")
                font.pixelSize:12;color:Theme.muted;wrapMode:Text.WordWrap;elide:Text.ElideNone
            }
            Rectangle {Layout.fillWidth:true;implicitHeight:1;color:Theme.line}
            Flow {
                Layout.fillWidth:true;spacing:10
                UiBusyButton {
                    objectName:"multiStart"
                    visible:!dialog.active
                    text:dialog.model.busy ? Theme.t("Подключаемся…") : dialog.joining ? Theme.t("Войти в комнату") : Theme.t("Начать совместное прослушивание")
                    busy:!!dialog.model.busy
                    primary:true
                    enabled:!dialog.model.busy && !!nameField.text.trim() && (!dialog.joining || !!invite.text.trim())
                    onClicked:{
                        const args={name:nameField.text.trim(),relays:relays.text,allowRelays:relayPermission.checked}
                        if(dialog.joining)args.invitation=invite.text.trim()
                        backend.command(dialog.joining ? "multi-join" : "multi-host",args)
                    }
                }
                UiButton {objectName:"multiResync";visible:dialog.guest && (!!dialog.model.connected || !!dialog.model.canRetry);text:dialog.model.connected ? Theme.t("Синхронизировать") : Theme.t("Подключиться снова");onClicked:backend.command("multi-resync")}
                UiButton {visible:!!dialog.model.error || (dialog.connecting && dialog.connectSeconds>=10);text:Theme.t("Сохранить журнал");onClicked:backend.command("export-logs")}
                UiButton {objectName:"multiLeave";visible:dialog.active || !!dialog.model.busy;text:dialog.host ? Theme.t("Закрыть комнату") : dialog.model.busy && !dialog.active ? Theme.t("Отменить") : Theme.t("Выйти из комнаты");onClicked:backend.command("multi-leave")}
            }
        }
    }
}

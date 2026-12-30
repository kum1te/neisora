import Neisora 1.0
import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import QtQuick.Controls.impl

UiDialog {
    id: dialog
    maximumWidth: 680
    initialFocusItem: closeButton
    property var profiles: null
    property int selected: 0
    readonly property var bank:backend.state.eqBank || ({names:[],selected:"",device:"",revision:"0"})
    readonly property string revision:bank.revision
    property int page:0
    property bool eqDetails:false
    property bool normDetails:false
    property bool managing:false
    function switchPage(index){
        if(page===index)return
        if(flush.running)save()
        page=index
        scroll.contentY=0
    }
    property bool confirming:false
    readonly property string outputName:{
        if(!bank.device)return ""
        if(bank.device.startsWith("default:"))return backend.state.systemOutputName || Theme.t("Как в системе")
        const device=backend.state.audio?.devices?.find(d=>d.name===bank.device)
        return device ? Theme.t(device.description) : bank.device
    }
    onRevisionChanged:if(visible) {
        flush.stop()
        confirming=false
        // The native property map updates eqBank before eqProfiles.
        Qt.callLater(dialog.reloadProfile)
    }
    function reloadProfile() {
        if(!visible)return
        profiles=JSON.parse(JSON.stringify(backend.state.eqProfiles))
        profileName.clear()
    }
    function changeProfile(operation,name="") {
        flush.stop()
        confirming=false
        backend.command("equalizer",{profiles:profiles,revision:revision,operation:operation,name:name})
    }
    readonly property var eq: profiles ? profiles.slots[profiles.slot] : null
    readonly property var band: eq ? eq.bands[selected] : null
    readonly property bool narrow: width < 555
    onAboutToShow: {
        profiles = JSON.parse(JSON.stringify(backend.state.eqProfiles))
        managing=false
        eqDetails=false
        normDetails=false
        confirming=false
        profileName.clear()
        scroll.contentY = 0
    }
    onAboutToHide: if (flush.running) save()
    function save() {
        flush.stop()
        changeProfile("edit")
    }
    Timer { id:flush; interval:120; onTriggered:dialog.save() }
    function update(mutator, live=false) {
        if (!profiles) return
        const draft=JSON.parse(JSON.stringify(profiles))
        const slot=draft.slots[draft.slot]
        mutator(slot,slot.bands[selected],draft)
        profiles=draft
        if (!live) save()
        else if (!flush.running) flush.start()
    }
    function preset(index) {
        const gains=[[0,0,0,0,0,0,0,0],[5,2,-1,0,0,0,1,1],[-3,-1,-2,0,1,3,1,0],[2,1,0,0,-1,-1.5,-2,-3]][index]
        update(e=>{
            e.enabled=true
            e.preamp=[0,-6,-4,-3][index]
            e.bands=[60,125,250,500,1000,2500,6000,12000].map((hz,i)=>({
                hz:hz,enabled:true,gain:gains[i],q:i===0 || i===7 ? .71 : 1,
                shape:i===0 ? "low" : i===7 ? "high" : "peak"
            }))
        })
    }
    // Magnitude of the bilinear biquads at a reference rate of 48 kHz.
    // The plotted response precedes preamp and nonlinear peak limiting.
    function response(freq) {
        let db=0
        for (const b of eq.bands) {
            if (!b.enabled || !b.gain) continue
            const a=Math.pow(10,b.gain/40)
            const x=Math.tan(Math.PI*freq/48000)/Math.tan(Math.PI*b.hz/48000)
            const w=b.shape==="high" ? 1/x : x
            const s=w*w, d=s/(b.q*b.q), t=(1-s)*(1-s)
            const ratio=b.shape==="peak" ? (t+d*a*a)/(t+d/(a*a))
                : a*a*((a-s)*(a-s)+a*d)/((1-a*s)*(1-a*s)+a*d)
            db+=10*Math.log10(ratio)
        }
        return db
    }
    component Chip:UiButton {
        implicitHeight:32
        leftPadding:11;rightPadding:11
        font.pixelSize:11
        palette.buttonText:primary ? Theme.accentText : Theme.text
    }
    component Parameter:ColumnLayout {
        id:param
        required property string label
        required property string field
        required property real low
        required property real high
        required property int digits
        property bool logarithmic:false
        readonly property bool globalField:["preamp","target_lufs","peak_dbtp","max_gain"].includes(field)
        readonly property real current:!dialog.eq ? 0 : globalField ? dialog.eq[field] : dialog.band[field]
        readonly property string display:current.toFixed(digits)
        Layout.fillWidth:true;Layout.minimumWidth:0;Layout.preferredWidth:140
        spacing:5
        function apply(v,live) {
            if(!Number.isFinite(v)) return
            const n=Number(Math.max(low,Math.min(high,v)).toFixed(digits))
            dialog.update((e,b)=>{if(globalField)e[field]=n;else b[field]=n},live)
        }
        RowLayout {
            Layout.fillWidth:true
            T {text:param.label;font.pixelSize:11;color:Theme.muted;Layout.fillWidth:true}
            UiTextField {
                id:entry
                Accessible.name:param.label
                Layout.preferredWidth:62;implicitHeight:29
                leftPadding:4;rightPadding:4;horizontalAlignment:Text.AlignHCenter
                text:param.display
                onActiveFocusChanged:if(activeFocus)selectAll()
                onEditingFinished:{
                    if(text.trim())param.apply(Number(text.replace(",",".")),false)
                    text=Qt.binding(()=>param.display)
                }
            }
        }
        MusicSlider {
            Layout.fillWidth:true;showHandle:true
            Accessible.name:param.label
            editScope:dialog.revision+"-"+dialog.selected+"-"+(dialog.profiles ? dialog.profiles.slot : 0)
            from:param.logarithmic ? Math.log(param.low) : param.low
            to:param.logarithmic ? Math.log(param.high) : param.high
            modelValue:param.logarithmic ? Math.log(Math.max(param.low,param.current)) : param.current
            stepSize:param.logarithmic ? .001 : Math.pow(10,-param.digits)
            liveEdits:!param.globalField || param.field==="preamp"
            onEdited:v=>param.apply(param.logarithmic ? Math.exp(v) : v,true)
            onCommitted:v=>param.apply(param.logarithmic ? Math.exp(v) : v,false)
        }
    }
    component Fold:Button {
        id:fold
        property bool expanded:false
        Layout.fillWidth:true
        implicitHeight:42
        padding:0
        hoverEnabled:true
        contentItem:RowLayout {
            T {Layout.fillWidth:true;text:fold.text;color:fold.hovered ? Theme.accent : Theme.muted;font.pixelSize:12}
            IconLabel {rotation:fold.expanded ? -90 : 90;icon.source:"qrc:/icons/chevron-right.svg";icon.width:15;icon.height:15;icon.color:Theme.muted}
        }
        background:Rectangle {color:"transparent";radius:6;border.width:fold.visualFocus ? 2 : 0;border.color:Theme.accent}
    }
    contentItem:DialogScroll {
        id:scroll
        implicitHeight:Math.min(form.implicitHeight+contentPadding*2,dialog.maximumContentHeight)
        contentHeight:form.implicitHeight+contentPadding*2
        ColumnLayout {
            id:form;width:scroll.availableContentWidth;spacing:20
            RowLayout {
                Layout.fillWidth:true
                ColumnLayout {
                    Layout.fillWidth:true;spacing:4
                    T {text:Theme.t("Звук");font.pixelSize:22;font.weight:Font.DemiBold}
                    T {Layout.fillWidth:true;text:dialog.bank.selected || Theme.t("Основной профиль");color:Theme.muted;font.pixelSize:12}
                }
                IconButton {id:closeButton;glyph:"close";text:Theme.t("Закрыть");onClicked:dialog.close()}
            }
            RowLayout {
                Layout.fillWidth:true;spacing:20
                Repeater {
                    model:[Theme.t("Эквалайзер"),Theme.t("Громкость")]
                    Button {
                        id:soundTab
                        required property int index
                        required property string modelData
                        objectName:index===0 ? "soundEqualizerTab" : "soundNormalizationTab"
                        Layout.fillWidth:true
                        implicitHeight:40;padding:0;hoverEnabled:true
                        Accessible.role:Accessible.PageTab
                        Accessible.name:modelData
                        Accessible.checkable:true
                        Accessible.checked:dialog.page===index
                        contentItem:T {text:parent.modelData;font.pixelSize:13;font.weight:dialog.page===parent.index ? Font.DemiBold : Font.Normal;color:dialog.page===parent.index ? Theme.text : Theme.muted;verticalAlignment:Text.AlignVCenter}
                        background:Item {
                            Rectangle {anchors.bottom:parent.bottom;width:parent.width;height:2;radius:1;color:dialog.page===soundTab.index ? Theme.accent : Theme.line}
                            Rectangle {anchors.fill:parent;radius:5;color:"transparent";border.width:soundTab.visualFocus ? 2 : 0;border.color:Theme.accent}
                        }
                        onClicked:dialog.switchPage(index)
                    }
                }
            }
            RowLayout {
                Layout.fillWidth:true;spacing:16
                ColumnLayout {
                    Layout.fillWidth:true;spacing:6
                    T {Layout.fillWidth:true;text:dialog.page===0 ? Theme.t("Настрой звучание") : Theme.t("Ровная громкость треков");font.pixelSize:15;font.weight:Font.Medium;wrapMode:Text.WordWrap}
                    T {Layout.fillWidth:true;text:dialog.page===0 ? Theme.t("Выбери пресет или измени кривую.") : Theme.t("Меньше перепадов при переключении музыки.");font.pixelSize:12;color:Theme.muted;wrapMode:Text.WordWrap;elide:Text.ElideNone}
                }
                UiSwitch {
                    objectName:dialog.page===0 ? "eqEnabled" : "normalizeAudio"
                    text:dialog.page===0 ? Theme.t("Эквалайзер") : Theme.t("Нормализация громкости")
                    checked:dialog.page===0 ? !!dialog.eq?.enabled : !!dialog.eq?.normalize
                    onToggled:{
                        if(dialog.page===0)dialog.update(e=>e.enabled=checked)
                        else dialog.update(e=>e.normalize=checked)
                        checked=Qt.binding(()=>dialog.page===0 ? !!dialog.eq?.enabled : !!dialog.eq?.normalize)
                    }
                }
            }
            ColumnLayout {
                id:eqPage
                visible:dialog.page===0
                Layout.fillWidth:true;spacing:16
                onVisibleChanged:if(visible && !Theme.reducedMotion)eqReveal.restart()
                NumberAnimation {id:eqReveal;target:eqPage;property:"opacity";from:.35;to:1;duration:150;easing.type:Easing.OutCubic}
                Flow {
                    Layout.fillWidth:true;spacing:8
                    Repeater {
                        model:[Theme.t("Ровно"),Theme.t("Бас"),Theme.t("Вокал"),Theme.t("Тепло")]
                        Chip {
                            required property int index
                            required property string modelData
                            text:modelData
                            onClicked:dialog.preset(index)
                        }
                    }
                }
            Rectangle {
                Layout.fillWidth:true;implicitHeight:dialog.narrow ? 158 : 184
                radius:14;color:Theme.background;border.color:Theme.line
                Item {
                    id:plot
                    anchors.fill:parent;anchors.margins:17;anchors.leftMargin:33;anchors.bottomMargin:28
                    function fx(hz){return width*Math.log(hz/20)/Math.log(1000)}
                    function gy(db){return height*(18-db)/36}
                    Repeater {
                        model:[-18,-9,0,9,18]
                        Item {
                            required property real modelData
                            y:plot.gy(modelData);width:plot.width
                            Rectangle {width:parent.width;height:1;color:parent.modelData===0 ? Theme.muted : Theme.line}
                            T {x:-26;y:-6;text:(modelData>0 ? "+" : "")+modelData;font.pixelSize:10;color:Theme.muted}
                        }
                    }
                    Repeater {
                        model:dialog.narrow ? [20,100,1000,5000,20000] : [20,50,100,250,500,1000,2500,5000,10000,20000]
                        Item {
                            required property real modelData
                            x:plot.fx(modelData);height:plot.height
                            Rectangle {height:parent.height;width:1;color:Theme.line}
                            T {x:-width/2;y:parent.height+8;text:modelData>=1000 ? modelData/1000+"k" : modelData;font.pixelSize:10;color:Theme.muted}
                        }
                    }
                    Canvas {
                        id:curve
                        anchors.fill:parent
                        property var source:dialog.eq
                        onWidthChanged:requestPaint()
                        onHeightChanged:requestPaint()
                        onSourceChanged:if(visible)requestPaint()
                        onVisibleChanged:if(visible)requestPaint()
                        onPaint:{
                            const ctx=getContext("2d")
                            ctx.reset()
                            if(!source || !width)return
                            ctx.beginPath()
                            for(let i=0;i<=300;i++){
                                const y=plot.gy(dialog.response(20*Math.pow(1000,i/300)))
                                if(i===0)ctx.moveTo(0,y)
                                else ctx.lineTo(width*i/300,y)
                            }
                            ctx.lineWidth=2;ctx.strokeStyle=Theme.accent;ctx.stroke()
                            ctx.lineTo(width,height/2);ctx.lineTo(0,height/2)
                            ctx.fillStyle=Qt.alpha(Theme.accent,.13);ctx.fill()
                        }
                    }
                    Repeater {
                        model:8
                        Rectangle {
                            required property int index
                            readonly property var point:dialog.eq?.bands[index]
                            readonly property bool chosen:dialog.selected===index
                            x:plot.fx(point?.hz || 20)-width/2;y:plot.gy(point?.gain || 0)-height/2
                            width:chosen ? 22 : 17;height:width;radius:width/2;z:chosen ? 2 : 1
                            color:chosen ? Theme.accent : Theme.surface
                            border.color:point?.enabled ? Theme.accent : Theme.muted
                            opacity:point?.enabled || chosen ? 1 : .55
                            T {anchors.centerIn:parent;text:index+1;font.pixelSize:10;color:parent.chosen ? Theme.accentText : Theme.text}
                        }
                    }
                    MouseArea {
                        id:drag
                        z:3;anchors.fill:parent;anchors.margins:-12
                        property bool moved:false
                        property point start
                        preventStealing:true
                        onPressed:mouse=>{
                            start=Qt.point(mouse.x,mouse.y)
                            let best=24,hit=-1
                            dialog.eq.bands.forEach((b,i)=>{
                                const d=Math.hypot(mouse.x+x-plot.fx(b.hz),mouse.y+y-plot.gy(b.gain))
                                if(d<best){best=d;hit=i}
                            })
                            mouse.accepted=hit>=0
                            if(hit>=0)dialog.selected=hit
                            moved=false
                        }
                        onPositionChanged:mouse=>{
                            if(!pressed || (!moved && Math.hypot(start.x-mouse.x,start.y-mouse.y)<3))return
                            moved=true
                            const hz=Math.round(20*Math.pow(1000,Math.min(1,Math.max(0,(mouse.x+x)/plot.width))))
                            const gain=Math.round(10*Math.max(-18,Math.min(18,18-36*(mouse.y+y)/plot.height)))/10
                            dialog.update((e,b)=>{b.hz=hz;b.gain=gain},true)
                        }
                        onReleased:if(moved)dialog.save()
                    }
                }
            }

                RowLayout {
                    Layout.fillWidth:true
                    T {Layout.fillWidth:true;text:Theme.t("Тяни точки, чтобы настроить частоты.");font.pixelSize:11;color:Theme.muted;wrapMode:Text.WordWrap}
                    Chip {objectName:"eqFlat";text:Theme.t("Сбросить");onClicked:dialog.preset(0)}
                }
                Fold {objectName:"eqDetails";text:Theme.t("Точная настройка");expanded:dialog.eqDetails;onClicked:dialog.eqDetails=!dialog.eqDetails}
                ColumnLayout {
                    visible:dialog.eqDetails
                    Layout.fillWidth:true;spacing:14
            Flow {
                Layout.fillWidth:true
                spacing:10
                Row {
                    spacing:6
                    Chip {icon.source:"qrc:/icons/chevron-left.svg";Accessible.name:Theme.t("Предыдущая полоса");onClicked:dialog.selected=(dialog.selected+7)%8}
                    Chip {text:Theme.t("Полоса ")+(dialog.selected+1);primary:!!dialog.band?.enabled;onClicked:dialog.update((e,b)=>b.enabled=!b.enabled)}
                    Chip {icon.source:"qrc:/icons/chevron-right.svg";Accessible.name:Theme.t("Следующая полоса");onClicked:dialog.selected=(dialog.selected+1)%8}
                }
                Row {
                    spacing:6
                    Repeater {
                        model:[Theme.t("Колокол"),Theme.t("Низкая полка"),Theme.t("Высокая полка")]
                        Chip {
                            required property int index
                            required property string modelData
                            readonly property string shape:["peak","low","high"][index]
                            text:modelData;primary:dialog.band?.shape===shape
                            onClicked:dialog.update((e,b)=>b.shape=shape)
                        }
                    }
                }
            }
            GridLayout {
                Layout.fillWidth:true;columns:dialog.narrow ? 2 : 4;columnSpacing:18;rowSpacing:10
                Parameter {label:Theme.t("Гц");field:"hz";low:20;high:20000;digits:0;logarithmic:true}
                Parameter {label:Theme.t("дБ");field:"gain";low:-18;high:18;digits:1}
                Parameter {label:"Q";field:"q";low:.1;high:12;digits:2;logarithmic:true}
                Parameter {label:Theme.t("Вход, дБ");field:"preamp";low:-24;high:12;digits:1}
            }
            RowLayout {
                Layout.fillWidth:true
                Chip {text:Theme.t("Лимитер");primary:!!dialog.eq?.limiter;onClicked:dialog.update(e=>e.limiter=!e.limiter)}
                Item {Layout.fillWidth:true}

            }

                }
            }
            ColumnLayout {
                id:normPage
                visible:dialog.page===1
                Layout.fillWidth:true;spacing:16
                onVisibleChanged:if(visible && !Theme.reducedMotion)normReveal.restart()
                NumberAnimation {id:normReveal;target:normPage;property:"opacity";from:.35;to:1;duration:150;easing.type:Easing.OutCubic}
                RowLayout {
                    Layout.fillWidth:true;spacing:8
                    Repeater {
                        model:[-18,-14,-11]
                        Chip {
                            required property int modelData
                            required property int index
                            Layout.fillWidth:true
                            Layout.preferredWidth:1
                            implicitHeight:42
                            text:[Theme.t("Тихо"),Theme.t("Стандартно"),Theme.t("Громко")][index]
                            primary:dialog.eq?.target_lufs===modelData
                            onClicked:dialog.update(e=>{e.normalize=true;e.target_lufs=modelData})
                        }
                    }
                }
                T {
                    Layout.fillWidth:true
                    text:dialog.eq?.normalize ? Theme.t("Громкость выравнивается автоматически. Ползунок плеера остаётся под твоим управлением.") : Theme.t("Включи выравнивание или выбери подходящий уровень.")
                    font.pixelSize:12;color:Theme.muted;wrapMode:Text.WordWrap;elide:Text.ElideNone
                }
                Fold {objectName:"normDetails";text:Theme.t("Точная настройка");expanded:dialog.normDetails;onClicked:dialog.normDetails=!dialog.normDetails}
                ColumnLayout {
                    visible:dialog.normDetails
                    Layout.fillWidth:true;spacing:16
                RowLayout {
                    visible:!!dialog.eq?.normalize
                    Layout.fillWidth:true
                    T {Layout.fillWidth:true;text:Theme.t("Ограничивать усиление");font.pixelSize:12;wrapMode:Text.WordWrap}
                    UiSwitch {
                        text:Theme.t("Ограничивать усиление")
                        checked:!!dialog.eq?.bounded
                        onToggled:{
                            dialog.update(e=>e.bounded=checked)
                            checked=Qt.binding(()=>!!dialog.eq?.bounded)
                        }
                    }
                }
                GridLayout {
                    visible:!!dialog.eq?.normalize
                    Layout.fillWidth:true
                    columns:dialog.narrow ? 1 : 2
                    columnSpacing:18
                    Parameter {label:dialog.eq?.bounded ? Theme.t("Цель, RMS dBFS") : Theme.t("Цель, LUFS");field:"target_lufs";low:-24;high:-10;digits:0}
                    Parameter {label:dialog.eq?.bounded ? Theme.t("Пик, dBFS") : Theme.t("Пик, dBTP");field:"peak_dbtp";low:-6;high:-1;digits:0}
                }
                Parameter {
                    visible:!!dialog.eq?.normalize && !!dialog.eq?.bounded
                    label:Theme.t("Максимальное усиление, дБ");field:"max_gain";low:0;high:12;digits:0
                }

                    T {
                        Layout.fillWidth:true
                        text:dialog.eq?.bounded ? Theme.t("Плавное выравнивание с ограничением усиления. Уровень измеряется по RMS.") : Theme.t("EBU R128. Выравнивание по воспринимаемой громкости. Тихие записи могут усиливаться более чем на 12 дБ.")
                        font.pixelSize:11;color:Theme.muted;wrapMode:Text.WordWrap;elide:Text.ElideNone
                    }
                }
            }
            Rectangle {Layout.fillWidth:true;implicitHeight:1;color:Theme.line}
            Fold {objectName:"soundProfiles";text:Theme.t("Профили и сравнение A/B");expanded:dialog.managing;onClicked:dialog.managing=!dialog.managing}
            ColumnLayout {
                visible:dialog.managing
                Layout.fillWidth:true
                spacing:10
                RowLayout {
                    Layout.fillWidth:true;spacing:8
                    T {text:Theme.t("Сравнение");font.pixelSize:12;color:Theme.muted;Layout.fillWidth:true}
                    Repeater {
                        model:["A","B"]
                        Chip {
                            required property int index
                            required property string modelData
                            primary:dialog.profiles?.slot===index
                            text:modelData
                            onClicked:dialog.update((e,b,p)=>p.slot=index)
                        }
                    }
                    Chip {text:Theme.t("Копия в ")+(dialog.profiles?.slot===0 ? "B" : "A");onClicked:dialog.update((e,b,p)=>p.slots[1-p.slot]=JSON.parse(JSON.stringify(e)))}
                }
                Flow {
                    Layout.fillWidth:true;spacing:6
                    Repeater {
                        model:[""].concat(dialog.bank.names)
                        Chip {
                            required property string modelData
                            text:modelData || Theme.t("Основной")
                            width:Math.min(implicitWidth,parent.width)
                            primary:modelData===dialog.bank.selected
                            onClicked:dialog.changeProfile("select",modelData)
                        }
                    }
                }
                RowLayout {
                    Layout.fillWidth:true
                    UiTextField {
                        id:profileName;objectName:"eqName"
                        placeholderText:Theme.t("Название копии")
                        Accessible.name:placeholderText
                        maximumLength:36
                        Layout.fillWidth:true;Layout.minimumWidth:0
                        onAccepted:if(createProfile.enabled)createProfile.clicked()
                    }
                    Chip {
                        id:createProfile;objectName:"eqCreate"
                        text:Theme.t("Создать")
                        enabled:!!profileName.text.trim() && dialog.bank.names.length<12 &&
                            !dialog.bank.names.includes(profileName.text.trim()) && profileName.text.trim()!==Theme.t("Основной")
                        onClicked:dialog.changeProfile("new",profileName.text.trim())
                    }
                }
                T {
                    visible:!!dialog.outputName
                    text:dialog.outputName+"  ·  "+(dialog.bank.bound || Theme.t("Без привязки"))
                    color:Theme.muted;font.pixelSize:11
                    Layout.fillWidth:true;Layout.minimumWidth:0
                }
                Flow {
                    Layout.fillWidth:true;spacing:6
                    Chip {
                        objectName:"eqLink"
                        visible:!!dialog.bank.selected && !dialog.confirming
                        enabled:!!dialog.bank.device
                        readonly property bool linked:dialog.bank.bound===dialog.bank.selected
                        text:linked ? Theme.t("Отвязать") : Theme.t("Для этого выхода")
                        onClicked:dialog.changeProfile(linked ? "unlink" : "link")
                    }
                    Chip {
                        visible:!!dialog.bank.selected
                        text:dialog.confirming ? Theme.t("Удалить профиль?") : Theme.t("Удалить")
                        destructive:dialog.confirming
                        onClicked:if(dialog.confirming)dialog.changeProfile("remove");else dialog.confirming=true
                    }
                    Chip {visible:dialog.confirming;text:Theme.t("Отмена");onClicked:dialog.confirming=false}
                }
                Rectangle {Layout.fillWidth:true;implicitHeight:1;color:Theme.line}
            }

            T {
                visible:!!backend.state.eqError
                Layout.fillWidth:true
                text:Theme.t(backend.state.eqError)
                font.pixelSize:12;color:"#ff9696";wrapMode:Text.WordWrap;elide:Text.ElideNone
            }
        }
    }
}

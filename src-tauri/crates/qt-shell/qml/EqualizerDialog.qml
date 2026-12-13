import Neisora 1.0
import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

UiDialog {
    id: dialog
    maximumWidth: 720
    initialFocusItem: closeButton
    property var profiles: null
    property int selected: 0
    readonly property var bank:backend.state.eqBank || ({names:[],selected:"",device:"",revision:"0"})
    readonly property string revision:bank.revision
    property bool managing:false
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
        readonly property real current:!dialog.eq ? 0 : field==="preamp" ? dialog.eq.preamp : dialog.band[field]
        readonly property string display:current.toFixed(digits)
        Layout.fillWidth:true;Layout.minimumWidth:0;Layout.preferredWidth:140
        spacing:5
        function apply(v,live) {
            if(!Number.isFinite(v)) return
            const n=Number(Math.max(low,Math.min(high,v)).toFixed(digits))
            dialog.update((e,b)=>{if(field==="preamp")e.preamp=n;else b[field]=n},live)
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
            liveEdits:true
            onEdited:v=>param.apply(param.logarithmic ? Math.exp(v) : v,true)
            onCommitted:v=>param.apply(param.logarithmic ? Math.exp(v) : v,false)
        }
    }
    contentItem:DialogScroll {
        id:scroll
        implicitHeight:Math.min(form.implicitHeight+contentPadding*2,dialog.maximumContentHeight)
        contentHeight:form.implicitHeight+contentPadding*2
        ColumnLayout {
            id:form;width:scroll.availableContentWidth;spacing:16
            RowLayout {
                Layout.fillWidth:true
                T {text:Theme.t("Эквалайзер");font.pixelSize:dialog.narrow ? 18 : 23;font.weight:Font.Bold;Layout.fillWidth:true}
                Chip {
                    objectName:"eqEnabled"
                    primary:!!dialog.eq?.enabled
                    text:primary ? Theme.t("Включён") : Theme.t("Выключен")
                    onClicked:dialog.update(e=>e.enabled=!e.enabled)
                }
                IconButton {id:closeButton;glyph:"close";text:Theme.t("Закрыть эквалайзер");onClicked:dialog.close()}
            }
            RowLayout {
                Layout.fillWidth:true
                spacing:9
                T {text:Theme.t("Профиль");font.pixelSize:11;color:Theme.muted}
                T {text:dialog.bank.selected || Theme.t("Основной");font.pixelSize:13;Layout.fillWidth:true;Layout.minimumWidth:0}
                Chip {
                    objectName:"eqManage"
                    text:dialog.managing ? Theme.t("Готово") : Theme.t("Профили")
                    onClicked:{dialog.managing=!dialog.managing;dialog.confirming=false}
                }
            }
            ColumnLayout {
                visible:dialog.managing
                Layout.fillWidth:true
                spacing:10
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
            Flow {
                Layout.fillWidth:true;spacing:6
                Repeater {
                    model:["A","B"]
                    Chip {
                        required property int index
                        required property string modelData
                        text:modelData;primary:dialog.profiles?.slot===index
                        Accessible.name:Theme.t("Профиль ")+text
                        onClicked:dialog.update((e,b,p)=>p.slot=index)
                    }
                }
                Item {width:6;height:1}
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
                Layout.fillWidth:true;implicitHeight:dialog.narrow ? 174 : 220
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
                        onSourceChanged:requestPaint()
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
            Flow {
                Layout.fillWidth:true
                spacing:10
                Row {
                    spacing:6
                    Chip {text:"‹";Accessible.name:Theme.t("Предыдущая полоса");onClicked:dialog.selected=(dialog.selected+7)%8}
                    Chip {text:Theme.t("Полоса ")+(dialog.selected+1);primary:!!dialog.band?.enabled;onClicked:dialog.update((e,b)=>b.enabled=!b.enabled)}
                    Chip {text:"›";Accessible.name:Theme.t("Следующая полоса");onClicked:dialog.selected=(dialog.selected+1)%8}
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
                Chip {text:Theme.t("Копия в ")+(dialog.profiles?.slot===0 ? "B" : "A");onClicked:dialog.update((e,b,p)=>p.slots[1-p.slot]=JSON.parse(JSON.stringify(e)))}
            }
            T {
                Layout.fillWidth:true;font.pixelSize:11;color:Theme.t(backend.state.eqError) ? "#ff9696" : Theme.muted
                text:Theme.t(backend.state.eqError) || Theme.t("Тяни точки или вводи значения. Кривая рассчитана для 48 кГц до входного усиления и лимитера.")
                wrapMode:Text.WordWrap;elide:Text.ElideNone
            }
        }
    }
}

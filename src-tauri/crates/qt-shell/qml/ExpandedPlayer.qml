import Neisora 1.0
import QtQuick
import QtQuick.Controls
import QtQuick.Controls.impl
import QtQuick.Layouts
import QtQuick.Effects

Rectangle {
    id:view
    objectName:"expandedPlayer"
    required property var app
    readonly property bool showLyrics: vm.lyricsVisible!==false
    property bool modalOpen: versions.visible
    property var vm: backend.state
    property var current: vm.current || ({})
    property var visualPreferences: vm.appearance && vm.appearance.preferences ? vm.appearance.preferences.visualizer : ({mode:"ribbon",intensity:.55,speed:1})
    property var lyrics: vm.lyrics || ({lines:[],plain:"",source:""})
    // Keep a negative clock during a positive offset so an initial 0:00 cue
    // stays inactive until its real timestamp.
    readonly property real lyricPosition: lyricsExposed ? (vm.position || 0) - (vm.lyricsOffset || 0) : -1
    readonly property real lyricSize: app.compact ? 24 : app.mobile ? 22 : Math.min(40, Math.max(24, width * .026))
    readonly property bool lyricsExposed: visible && app.visible && visuals.surfaceExposed && showLyrics
    readonly property bool animateLyrics: lyricsExposed && !visuals.reducedMotion
    property int activeLine: {
        let low=0,high=lyrics.lines.length
        while(low<high) {let mid=(low+high)>>1;if(lyrics.lines[mid].time<=lyricPosition+.08)low=mid+1;else high=mid}
        return low-1
    }
    // Interpolate the native clock only for real word timestamps, just as the
    // reference player does. Never run beyond half a second without a new sample.
    property real wordElapsed:0
    readonly property bool wordPlayback:lyricsExposed && !!lyrics.synced && activeLine>=0 && activeLine<lyrics.lines.length && !!lyrics.lines[activeLine].words && lyrics.lines[activeLine].words.length>0 && !!vm.active && !vm.paused && !vm.buffering && !vm.resolving && !vm.queueLoading
    readonly property real wordPosition:lyricPosition+(wordPlayback ? wordElapsed : 0)
    onLyricPositionChanged:{wordElapsed=0;wordFrames.pending=0}
    onWordPlaybackChanged:{wordElapsed=0;wordFrames.pending=0}
    FrameAnimation {
        id:wordFrames
        property real pending:0
        running:view.wordPlayback && view.wordElapsed<.5
        onRunningChanged:pending=0
        onTriggered:{
            pending+=frameTime
            if(pending>=.032){view.wordElapsed=Math.min(.5,view.wordElapsed+pending);pending=0}
        }
    }
    onActiveLineChanged:if(lines)Qt.callLater(lines.follow)
    property string requestedTrack: ""
    color: Theme.background
    RadialGlow {anchors.fill:parent;cx:.15;cy:Theme.frosted ? .6 : .7;strength:Theme.frosted ? .15 : .08;tint:Theme.accent;stop:.65}
    readonly property string lyricKey: current.id ? current.id+"@"+(vm.playbackGeneration || "") : ""
    function requestCurrentLyrics() {
        if(!visible || !showLyrics || !lyricKey || requestedTrack===lyricKey)return
        requestedTrack=lyricKey
        backend.command("lyrics")
    }
    onVisibleChanged: {
        if(!visible)versions.close()
        else {bodyScroll.contentY=0;requestedTrack="";Qt.callLater(requestCurrentLyrics)}
    }
    onShowLyricsChanged:if(!showLyrics)versions.close();else Qt.callLater(requestCurrentLyrics)
    onLyricKeyChanged: {
        if(versions)versions.close()
        if(lines)lines.resetFollow()
        Qt.callLater(requestCurrentLyrics)
    }
    NativeVisualizer {
        id:visuals; objectName:"nativeVisualizer"
        anchors.fill:parent
        mode:view.visualPreferences.mode || "ribbon"
        sensitivity:view.visualPreferences.sensitivity ?? .45
        intensity:view.visualPreferences.intensity===undefined ? .55 : view.visualPreferences.intensity
        speed:view.visualPreferences.speed || 1
        accent:Theme.accent
        running:!!view.vm.active && !view.vm.paused && !view.vm.buffering && !view.vm.resolving && !view.vm.queueLoading
        onAnalysisEnabledChanged:backend.command("visualizer-active",{enabled:analysisEnabled})
    }
    Binding {target:Theme;property:"reducedMotion";value:visuals.reducedMotion}
    Connections {target:backend;function onAudioLevel(rms,peak){visuals.setLevels(rms,peak)}}
    Component.onDestruction:backend.command("visualizer-active",{enabled:false})
    RowLayout {
        x:view.app.mobile ? 22 : 35;y:0;width:parent.width-x*2;height:view.height<=540 && !view.app.compact ? 58 : view.app.mobile ? 65 : 79
        Wordmark {}
        Item {Layout.fillWidth:true}
        T {visible:!view.app.mobile;text:Theme.t("СЕЙЧАС ИГРАЕТ");color:Theme.muted;font.pixelSize:9;font.weight:Font.DemiBold;font.letterSpacing:2.1}
        Item {Layout.fillWidth:true}
        RowLayout {spacing:view.app.mobile ? 5 : 14
            IconButton {objectName:"expandedEqualizer";glyph:"equalizer";iconSize:21;text:Theme.t("Эквалайзер");enabled:!!vm.eqProfiles;selectedBackground:false;selected:!!vm.eqProfiles?.slots[vm.eqProfiles.slot].enabled;onClicked:view.app.openEqualizer()}
            IconButton {objectName:"lyricVersionsButton";glyph:"list-filter";iconSize:21;text:Theme.t("Выбрать версию текста");enabled:!vm.lyricsLoading;visible:view.showLyrics && current.source!=="local";onClicked:versions.open()}
            IconButton {objectName:"expandedLyricsToggle";glyph:"captions";iconSize:23;text:Theme.t("Показывать текст песни");selected:view.showLyrics;onClicked:backend.command("lyrics-visibility",{enabled:!view.showLyrics})}
            IconButton {id:closeButton;objectName:"expandedClose";glyph:"close";iconSize:23;text:Theme.t("Свернуть плеер");onClicked:view.app.closeExpanded(closeButton.focusReason)}
        }
    }
    Flickable {
        id:bodyScroll;objectName:"expandedBodyScroll"
        function revealFocus(){
            if(!view.visible)return
            const focused=view.app.activeFocusItem
            if(!focused)return
            let ancestor=focused
            while(ancestor && ancestor!==contentItem)ancestor=ancestor.parent
            if(!ancestor)return
            const top=focused.mapToItem(contentItem,0,0).y,bottom=top+Math.min(focused.height,height-16)
            if(top<contentY+8)contentY=Math.max(0,top-8)
            else if(bottom>contentY+height-8)contentY=Math.min(Math.max(0,contentHeight-height),bottom-height+8)
        }
        Connections {target:view.app;function onActiveFocusItemChanged(){Qt.callLater(bodyScroll.revealFocus)}}
        onHeightChanged:Qt.callLater(revealFocus)
        onWidthChanged:Qt.callLater(revealFocus)
        anchors.fill:parent
        readonly property real sideInset:view.app.compact ? 22 : view.app.mobile ? 24 : Math.min(155,parent.width*.08)
        anchors.leftMargin:0;anchors.rightMargin:0
        anchors.topMargin:view.app.compact ? 76 : view.height<=540 ? 65 : view.app.mobile ? 80 : view.height<=760 ? 85 : 100;anchors.bottomMargin:view.app.compact ? 18 : view.height<=540 ? 14 : view.app.mobile ? 20 : view.height<=760 ? 25 : 45
        contentWidth:width;contentHeight:Math.max(height,body.implicitHeight);clip:true;boundsBehavior:Flickable.StopAtBounds
        GridLayout {
        id:body;x:bodyScroll.sideInset;width:bodyScroll.width-x*2;height:Math.max(bodyScroll.height,implicitHeight);columns:view.app.compact || !view.showLyrics ? 1 : 2
        columnSpacing:view.app.mobile ? 24 : view.height<=540 ? 25 : Math.min(130,Math.max(40,view.width*.07));rowSpacing:18
        Item {
            objectName:"expandedControlCell"
            Layout.fillWidth:true;Layout.preferredWidth:view.app.compact || !view.showLyrics ? body.width : (body.width-body.columnSpacing)*(view.app.mobile ? .5 : .475);Layout.horizontalStretchFactor:view.app.mobile ? 1 : 95;Layout.minimumWidth:0
            Layout.fillHeight:!view.app.compact || !view.showLyrics;Layout.minimumHeight:implicitHeight;implicitHeight:controls.implicitHeight
        ColumnLayout {
            id:controls
            objectName:"expandedControlColumn"
            anchors.centerIn:parent;width:Math.min(parent.width,view.app.compact ? 390 : 510);height:implicitHeight;spacing:0
            Cover {
                objectName:"expandedCover"
                readonly property real extent:Math.min(controls.width,view.app.compact ? Math.min(view.width*(view.showLyrics ? .48 : .75),view.height*(view.showLyrics ? .27 : .44)) : view.height*(view.height<=540 ? .35 : view.app.mobile ? .36 : view.height<=760 ? .41 : .49))
                Layout.alignment:Qt.AlignHCenter;Layout.preferredWidth:extent;Layout.minimumWidth:extent;Layout.maximumWidth:extent
                Layout.preferredHeight:extent;Layout.minimumHeight:extent;Layout.maximumHeight:extent
                // The mini player has its own thumbnail. Drop the large
                // decoded image when this view closes. Round up in steps so
                // a resize does not start a new decode for every pixel.
                imageKey:view.visible ? (view.current.image || "") : ""
                pixelSize:Math.min(800,Math.max(256,Math.ceil(extent*1.25/128)*128))
                cacheDecoded:false
                radius:17;shadowEnabled:true;color:Theme.surface;placeholderSize:70;placeholderColor:Theme.text
            }
            TextLink { onClicked:view.app.openDetails(view.current);Layout.fillWidth: true; Layout.topMargin:view.app.compact ? 14 : view.height<760 ? 16 : 25; text: view.current.title || ""; font.pixelSize:view.app.compact ? 20 : view.height<=540 ? 20 : view.app.mobile ? 21 : view.height<=760 ? 23 : Math.min(32,Math.max(21,view.width*.021)); font.weight:Theme.cssWeight(630);font.letterSpacing:-.8;cssLineHeight:1.2; wrapMode: Text.WordWrap; maximumLineCount:view.app.compact ? 1 : 2 }
            ArtistCredit {Layout.fillWidth:true;Layout.topMargin:view.app.compact ? 5 : 9;app:view.app;entry:view.current;pixelSize:view.app.mobile ? 12 : 14}
            MusicSlider {objectName:"expandedSeekSlider";Accessible.name:Theme.t("Позиция трека"); Layout.fillWidth: true; Layout.topMargin:view.app.compact ? 16 : view.height<=540 ? 12 : view.height<=760 ? 19 : 26;from:0; to: Math.max(1,vm.duration || 0); modelValue: view.visible ? (vm.position || 0) : 0; enabled: !view.app.multiGuest && vm.duration>0; editScope:String(vm.playbackGeneration || "0");onCommitted:(newValue,scope)=>backend.command("seek",{value:newValue,generation:scope}) }
            RowLayout {Layout.fillWidth:true;Layout.topMargin:11
                T { text: view.visible ? view.app.time(vm.position) : ""; font.pixelSize: 10; color: Theme.muted }
                Item { Layout.fillWidth: true }
                T { text: view.app.time(vm.duration); font.pixelSize: 10; color: Theme.muted }
            }
            RowLayout {
                id:transport
                objectName:"expandedTransport"
                // Reserve the play circle first. Fit the secondary controls and
                // gaps into the actual column, including split lyrics layouts.
                readonly property int sides:view.current.source==="local" ? 5 : 6
                readonly property int diameter:controls.width<320 ? 44 : view.height<=760 ? 47 : 57
                readonly property int pitch:Math.floor((controls.width-diameter)/sides)
                readonly property int side:Math.min(39,Math.max(28,pitch-5))
                spacing:Math.max(0,Math.min(22,pitch-side))
                Layout.alignment:Qt.AlignHCenter
                Layout.topMargin:view.app.compact ? 10 : view.height<=540 ? 9 : view.height<=760 ? 12 : 18
                IconButton {implicitWidth:transport.side;implicitHeight:Math.max(34,implicitWidth);iconSize:19; glyph: "shuffle"; text: Theme.t("Перемешать"); selected:!!vm.shuffled;selectedBackground:false;busy:!!vm.shuffleBusy;enabled:!view.app.multiGuest && !vm.dynamic && !vm.shuffleBusy; onClicked: backend.command("shuffle") }
                IconButton {implicitWidth:transport.side;implicitHeight:Math.max(34,implicitWidth);iconSize:19; enabled:!view.app.multiGuest;glyph: vm.repeat==="one" ? "repeat-one" : "repeat"; text: Theme.t("Повтор"); selected:vm.repeat!=="off";selectedBackground:false; onClicked: backend.command("repeat") }
                IconButton {implicitWidth:transport.side;implicitHeight:Math.max(34,implicitWidth);enabled:!view.app.multiGuest;glyph:"previous"; text: Theme.t("Предыдущий"); iconSize:25; onClicked: backend.command("previous") }
                IconButton {objectName:"expandedPlayToggle";prominent:true;brightenOnHover:true;iconSize:25; busy:!!vm.resolving || !!vm.buffering || !!vm.queueLoading; implicitWidth:transport.diameter;implicitHeight:implicitWidth; glyph: vm.paused || !vm.active ? "play-filled" : "pause-filled"; text: vm.paused || !vm.active ? Theme.t("Продолжить") : Theme.t("Пауза"); enabled:!view.app.multiGuest && !vm.resolving && !vm.queueLoading; onClicked: backend.command("toggle") }
                IconButton {implicitWidth:transport.side;implicitHeight:Math.max(34,implicitWidth);enabled:!view.app.multiGuest;glyph:"next"; text: Theme.t("Следующий"); iconSize:25; onClicked: backend.command("next") }
                IconButton {implicitWidth:transport.side;implicitHeight:Math.max(34,implicitWidth);iconSize:22; glyph:"list-plus"; text:Theme.t("Добавить в плейлист"); visible:view.current.source!=="local";onClicked:view.app.addToPlaylist("current") }
                IconButton {implicitWidth:transport.side;implicitHeight:Math.max(34,implicitWidth);iconSize:22; objectName:"expandedQueueButton";glyph: "queue"; text: Theme.t("Очередь"); onClicked:view.app.showQueueFromExpanded() }
            }
        }
        }
        ColumnLayout {
            objectName:"expandedLyricsColumn"
            visible:view.showLyrics;spacing:0;Layout.fillWidth:true;Layout.fillHeight:true;Layout.preferredWidth:view.app.compact ? body.width : (body.width-body.columnSpacing)*(view.app.mobile ? .5 : .525);Layout.horizontalStretchFactor:view.app.mobile ? 1 : 105;Layout.minimumWidth:0;Layout.minimumHeight:view.app.compact ? 160 : 0
            Item {
                Layout.fillWidth: true; Layout.fillHeight: true
                ListView {
                    id:lines
                    objectName:"lyricsScroll"
                    anchors.fill: parent; clip:true; reuseItems:true; cacheBuffer: 150
                    visible: !!view.lyrics.synced
                    model: view.visible && view.showLyrics ? view.lyrics.lines : null
                    currentIndex:-1
                    highlightFollowsCurrentItem:false
                    property bool initialPosition:true
                    readonly property bool following: view.lyricsExposed && visible
                    function resetFollow() {
                        if(!centerMotion || !resumeFollow) return
                        centerMotion.stop()
                        resumeFollow.stop()
                        initialPosition=true
                        if(following) Qt.callLater(follow)
                    }
                    function holdFollow() {
                        centerMotion.stop()
                        if(following) resumeFollow.restart()
                    }
                    function follow() {
                        if(!following || resumeFollow.running || dragging || !count || height<=0) return
                        const index=view.activeLine
                        if(index<0) {
                            centerMotion.stop()
                            positionViewAtBeginning()
                            return
                        }
                        if(index>=count) return
                        forceLayout()
                        const row=itemAtIndex(index)
                        // A distant seek has no delegate yet. Ask ListView to
                        // materialize it without traversing every skipped lyric.
                        if(!row || initialPosition || !view.animateLyrics) {
                            initialPosition=false
                            centerMotion.stop()
                            positionViewAtIndex(index,ListView.Center)
                            return
                        }
                        const minY=originY-topMargin
                        const maxY=Math.max(minY,originY+contentHeight-height+bottomMargin)
                        const target=Math.max(minY,Math.min(maxY,row.y+(row.height-height)/2))
                        if(centerMotion.running && Math.abs(centerMotion.to-target)<.75) return
                        centerMotion.stop()
                        if(Math.abs(target-contentY)<1) return
                        centerMotion.to=target
                        centerMotion.start()
                    }
                    NumberAnimation {
                        id:centerMotion
                        target:lines;property:"contentY"
                        duration:460
                        easing.type:Easing.BezierSpline;easing.bezierCurve:[.22,.72,.18,1,1,1]
                    }
                    onCountChanged:Qt.callLater(follow)
                    onModelChanged:resetFollow()
                    // Wrapped delegates refine their heights after initial layout.
                    onContentHeightChanged:Qt.callLater(follow)
                    onWidthChanged:Qt.callLater(follow)
                    onHeightChanged:Qt.callLater(follow)
                    onDraggingChanged:holdFollow()
                    onFollowingChanged:resetFollow()
                    Timer {id:resumeFollow;interval:3550;onTriggered:lines.follow()}
                    WheelHandler {onWheel:event=>{lines.holdFollow();event.accepted=false}}
                    leftMargin:12;rightMargin:12
                    topMargin:Math.max(0,height*.5-view.lyricSize*.7-12)
                    bottomMargin:topMargin
                    delegate: ItemDelegate {
                        id: lyricLine
                        Accessible.name:modelData.text || Theme.t("Музыкальная пауза")
                        Accessible.description:Theme.t("Перемотать к этой строке")
                        onActiveFocusChanged:if(activeFocus) {
                            lines.holdFollow()
                            lines.positionViewAtIndex(index,ListView.Contain)
                        }
                        required property var modelData
                        required property int index
                        width:Math.max(0,lines.width-24); padding: 0; topPadding:12; bottomPadding:12
                        readonly property bool active: index===view.activeLine
                        readonly property bool timed: active && !!modelData.words && modelData.words.length>0
                        readonly property int distance:Math.abs(index-view.activeLine)
                        property real depth:Math.min(3,distance)
                        Behavior on depth {enabled:view.animateLyrics; NumberAnimation {duration:440;easing.type:Easing.OutCubic}}
                        property real emphasis: active ? 1 : 0
                        Behavior on emphasis {
                            enabled:view.animateLyrics
                            NumberAnimation {duration:360;easing.type:Easing.OutCubic}
                        }
                        background: Item {}
                        contentItem: Item {
                            transformOrigin:Item.Left
                            scale:view.animateLyrics ? 1-.032*lyricLine.depth : 1
                            transform:Translate {x:view.animateLyrics ? 5*lyricLine.depth : 0}
                            implicitHeight:lyricLine.timed && words.implicitHeight>0 ? words.implicitHeight : lineText.implicitHeight
                            // Blur the entire ink layer so the glow can spread
                            // past word boundaries without clipping each glyph.
                            // Only the active and fading rows own effects.
                            Loader {
                                anchors.fill:parent
                                active:view.lyricsExposed && lyricLine.emphasis>0
                                opacity:lyricLine.emphasis*.85
                                sourceComponent:MultiEffect {
                                    source:ink
                                    colorization:1;colorizationColor:Theme.accent
                                    blurEnabled:true;blur:.28;blurMax:32
                                    shadowEnabled:true;shadowColor:Theme.accent
                                    shadowOpacity:.6;shadowBlur:.9
                                    shadowHorizontalOffset:0;shadowVerticalOffset:0
                                }
                            }
                            Item {
                                id:ink
                                anchors.fill:parent
                                readonly property real dim:lyricLine.hovered ? .76 : Math.max(.16,.51-.108*lyricLine.depth)*(lyricLine.index<view.activeLine ? .8 : 1)
                                opacity:dim+(1-dim)*lyricLine.emphasis
                                T {
                                    id:lineText
                                    width:parent.width
                                    text:lyricLine.modelData.text || "♪"
                                    font.pixelSize:view.lyricSize
                                    font.weight:Theme.cssWeight(650)
                                    font.letterSpacing:-.8
                                    cssLineHeight:1.4
                                    wrapMode:Text.Wrap;elide:Text.ElideNone
                                    visible:!lyricLine.timed
                                }
                                Flow {
                                    id:words
                                    width:parent.width;spacing:0
                                    visible:lyricLine.timed
                                    Repeater {
                                        model:words.visible && view.lyricsExposed ? lyricLine.modelData.words : []
                                        KaraokeWord {
                                            required property var modelData
                                            segment:modelData;position:view.wordPosition
                                            pixelSize:view.lyricSize
                                        }
                                    }
                                }
                            }
                        }
                        onClicked:{
                            resumeFollow.stop()
                            backend.command("seek",{value:Math.max(0,modelData.time+(vm.lyricsOffset || 0)),generation:vm.playbackGeneration})
                            Qt.callLater(lines.follow)
                        }
                    }
                }
                ScrollView { anchors.fill: parent; ScrollBar.vertical.policy:ScrollBar.AlwaysOff; visible: !view.lyrics.synced && !!view.lyrics.plain
                    ScrollBar.horizontal.policy:ScrollBar.AlwaysOff
                    contentWidth: availableWidth
                    PlainText {
                        id:plainLyrics
                        width:parent.width;leftPadding:12;rightPadding:12;text:view.lyrics.plain
                        font.pixelSize:27;font.weight:550;cssLineHeight:1.65
                        // QTextDocument places fixed-height lines at the bottom of
                        // the line box; CSS divides the extra leading equally.
                        readonly property real leading:Math.max(0,font.pixelSize*cssLineHeight-plainMetrics.height)/2
                        topPadding:70-leading;bottomPadding:70+leading
                        FontMetrics {id:plainMetrics;font:plainLyrics.font}
                    }
                }
                Column {anchors.centerIn:parent;width:parent.width;spacing:20;visible:!!vm.lyricsLoading || (!view.lyrics.lines.length && !view.lyrics.plain)
                    property bool failed:!!Theme.t(vm.lyricsStatus) && Theme.t(vm.lyricsStatus)!==Theme.t("Текст пока не найден")
                    UiBusyIndicator {anchors.horizontalCenter:parent.horizontalCenter;implicitWidth:25;implicitHeight:25;palette.dark:Theme.muted;running:!!vm.lyricsLoading;visible:running}
                    IconLabel {anchors.horizontalCenter:parent.horizontalCenter;visible:!vm.lyricsLoading;width:32;height:32;icon.source:"qrc:/icons/music.svg";icon.width:32;icon.height:32;icon.color:Theme.muted}
                    T {width:parent.width;text:vm.lyricsLoading ? Theme.t("Ищем текст") : parent.failed ? Theme.t(vm.lyricsStatus) : Theme.t("Текст появится после запуска трека");font.pixelSize:13;cssLineHeight:1.8;horizontalAlignment:Text.AlignHCenter;wrapMode:Text.WordWrap;elide:Text.ElideNone;color:Theme.muted}
                    UiButton {anchors.horizontalCenter:parent.horizontalCenter;implicitHeight:font.pixelSize*1.8+24;visible:!vm.lyricsLoading && parent.failed;text:Theme.t("Ещё раз");icon.source:"qrc:/icons/refresh.svg";icon.width:14;icon.height:14;onClicked:backend.command("lyrics",{refresh:true})}
                }
            }
            Item {
                visible:!!view.lyrics.synced;Layout.fillWidth:true
                Layout.preferredHeight:36
                Row {
                    anchors.horizontalCenter:parent.horizontalCenter
                    anchors.bottom:parent.bottom
                    spacing:3
                        TimingButton {text:"−";Accessible.name:Theme.t("Текст раньше на полсекунды");onClicked:backend.command("lyric-offset",{delta:-.5})}
                        TimingButton {objectName:"lyricsOffsetReset";implicitWidth:56;font.pixelSize:11;text:((vm.lyricsOffset || 0)>0 ? "+" : "")+(vm.lyricsOffset || 0).toFixed(1)+Theme.t(" с");Accessible.name:Theme.t("Сбросить смещение текста");onClicked:backend.command("lyric-offset")}
                        TimingButton {text:"+";Accessible.name:Theme.t("Текст позже на полсекунды");onClicked:backend.command("lyric-offset",{delta:.5})}
                }
            }
            Item {
                visible:!view.lyrics.synced && !!view.lyrics.plain;Layout.fillWidth:true;Layout.preferredHeight:24
                Row {anchors.horizontalCenter:parent.horizontalCenter;y:12;spacing:5
                    TimingButton {text:Theme.t("Искать снова");font.pixelSize:10;implicitHeight:12;implicitWidth:contentItem.implicitWidth+10;accented:true;onClicked:backend.command("lyrics",{refresh:true})}
                }
            }
        }
    }
    }
    component KaraokeWord:Item {
        id:word
        objectName:"karaokeWord"
        required property var segment
        required property real position
        required property real pixelSize
        readonly property real progress:Math.max(0,Math.min(1,(position-segment.time)/Math.max(.01,segment.end-segment.time)))
        readonly property real lift:view.animateLyrics ? Math.sin(Math.PI*progress) : 0
        transform:Translate {y:-word.lift*word.pixelSize*.085}
        implicitWidth:base.implicitWidth;implicitHeight:base.implicitHeight
        T {id:base;text:word.segment.text;font.pixelSize:word.pixelSize;font.weight:Theme.cssWeight(650);font.letterSpacing:-.8;cssLineHeight:1.4;opacity:.3}
        // Clip the fill only. The row composites both halos after clipping.
        Item {
            objectName:"wordFillMask"
            y:-8;width:base.implicitWidth*word.progress;height:base.implicitHeight+16;clip:true
            T {y:8;text:base.text;font:base.font;cssLineHeight:1.4;color:Theme.mix(Theme.accent,Theme.text,word.lift*.7)}
        }
    }
    component TimingButton:Button {
        id:timing
        property bool accented:false
        implicitHeight:contentItem.implicitHeight+8;implicitWidth:contentItem.implicitWidth+14
        font.family:Theme.fontFamily;font.pixelSize:13
        padding:0
        contentItem:T {text:timing.text;font:timing.font;horizontalAlignment:Text.AlignHCenter;verticalAlignment:Text.AlignVCenter;color:timing.hovered || timing.accented ? Theme.accent : Theme.muted}
        background:Rectangle {radius:5;color:timing.hovered ? Qt.alpha(Theme.accent,.08) : "transparent";border.width:timing.visualFocus ? 1 : 0;border.color:Theme.accent}
    }
    Connections {target:backend;function onWindowRequested(action){if(action==="lyric-choice-saved")versions.close()}}
    LyricVersions { id: versions; app: view.app }
}

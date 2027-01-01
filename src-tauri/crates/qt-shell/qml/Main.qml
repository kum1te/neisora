import Neisora 1.0
import QtQuick
import QtQuick.Controls
import QtQuick.Controls.impl
import QtQuick.Templates as ControlsTemplate
import QtQuick.Layouts
import QtQuick.Window
import QtQuick.Effects
import QtQuick.Dialogs as NativeDialogs

ApplicationWindow {
    id: window
    title: "neisora"
    width: 1360; height: 860
    minimumWidth: 420; minimumHeight: 440
    visible: true
    color: Theme.background
    palette.window:Theme.surface
    palette.windowText:Theme.text
    palette.base:Theme.background
    palette.alternateBase:Theme.surface
    palette.text:Theme.text
    palette.button:Theme.surface
    palette.buttonText:Theme.text
    palette.brightText:Theme.text
    palette.toolTipBase:Theme.surface
    palette.toolTipText:Theme.text
    palette.placeholderText:Theme.muted
    palette.highlight:Theme.accent
    palette.highlightedText:Theme.accentText
    palette.light:Theme.mix(Theme.text,Theme.surface,.035)
    palette.midlight:Theme.mix(Theme.text,Theme.surface,.12)
    palette.mid:Theme.mix(Theme.text,Theme.surface,.3)
    palette.dark:Theme.line
    palette.shadow:"black"
    palette.link:Theme.accent
    palette.linkVisited:Theme.accent
    background: Rectangle { color: window.color }
    flags: Qt.Window | Qt.FramelessWindowHint
    property bool queueOpen: false
    property var contextMenu:null
    function dismissContextMenus(){if(contextMenu)contextMenu.close()}
    // Adapted from themm-s' PR #6 (issue #4). Explicitly leave Maximized
    // before native Windows dragging so the caption button tracks actual state.
    function startWindowMove(globalPosition){
        if(Qt.platform.os==="windows" && visibility===Window.Maximized){
            const anchor=Math.max(0,Math.min(1,(globalPosition.x-x)/Math.max(1,width)))
            const top=Math.max(0,Math.min(48,globalPosition.y-y))
            showNormal()
            x=Math.round(globalPosition.x-width*anchor)
            y=Math.round(globalPosition.y-top)
        }
        startSystemMove()
    }
    function toggleMaximized(){
        if(visibility===Window.Maximized)showNormal()
        else showMaximized()
    }
    onWidthChanged:dismissContextMenus()
    onHeightChanged:dismissContextMenus()
    property bool expanded: false
    property var expandedReturnFocus:null
    property int expandedFocusReason:Qt.OtherFocusReason
    function openExpanded(opener){expandedReturnFocus=opener || activeFocusItem;expandedFocusReason=opener && opener.focusReason!==undefined ? opener.focusReason : Qt.OtherFocusReason;expanded=true}
    function closeExpanded(reason){if(reason!==undefined)expandedFocusReason=reason;expanded=false}
    function showQueueFromExpanded(){queueOpen=true;expandedReturnFocus=queueHost.item?.entryFocusTarget || null;closeExpanded(Qt.TabFocusReason)}
    onExpandedChanged:{
        dismissContextMenus()
        Qt.callLater(function(){
            if(window.modalOpen)return
            if(window.expanded)expandedView.forceActiveFocus(Qt.OtherFocusReason)
            else {
                const target=window.expandedReturnFocus
                window.expandedReturnFocus=null
                if(target && target.visible && target.enabled)target.forceActiveFocus(window.expandedFocusReason)
                else browserScene.forceActiveFocus(Qt.OtherFocusReason)
            }
        })
    }
    readonly property bool settingsOpen: page==="settings"
    // Animate the existing views without destroying focus, scroll or delegates.
    property real pageProgress: 1
    readonly property bool canAnimate: !Theme.reducedMotion && visible && visibility!==Window.Minimized && !expanded
    onCanAnimateChanged: if (!canAnimate) { pageEnter.stop(); pageProgress=1 }
    NumberAnimation {
        id:pageEnter
        target:window; property:"pageProgress"
        from:.58; to:1; duration:125
        easing.type:Easing.BezierSpline
        easing.bezierCurve:[.2,.65,.3,1,1,1]
    }
    Connections {
        target:Theme
        function onMotionChanged(){
            if(!Theme.motion){
                queueBehavior.enabled=false;queueReveal.stop()
                queuePanel.reveal=Qt.binding(()=>window.queueOpen ? 1 : 0)
                queueBehavior.enabled=Qt.binding(()=>Theme.motion)
                expandedBehavior.enabled=false;expandedReveal.stop()
                expandedView.reveal=Qt.binding(()=>window.expanded ? 1 : 0)
                expandedBehavior.enabled=Qt.binding(()=>Theme.motion)
                pageEnter.stop();window.pageProgress=1
            }
        }
    }
    property bool small: width <= 1000
    property bool mobile:width<=760
    property bool compact:width<=540
    property bool frosted:false
    property int shellInset:frosted ? (mobile ? 8 : 14) : 0
    readonly property bool reserveQueue:(queueOpen || queuePanel.reveal>0) && width-sidebarWidth-queueWidth>=440
    readonly property bool queueOverlay:queueOpen && !reserveQueue
    property var vm: backend.state
    property var current: vm.current || ({})
    property var sections: backend.sections
    property string page: "home"
    property string heading: Theme.t("Для тебя")
    readonly property bool multiGuest:vm.multi?.role==="guest"
    property bool modalOpen: multiDialog.showing || statsDialog.showing || updateDialog.showing || equalizer.showing || playlistDialog.showing || shareDialog.showing || contentsDialog.showing || sleepDialog.showing || folderDialog.visible || expandedView.modalOpen || (settingsPage && settingsPage.modalOpen) || false
    function hasInputFocus(item) {
        for(let focused=item;focused;focused=focused.parent) {
            if(focused instanceof TextInput || focused instanceof TextEdit || focused instanceof ControlsTemplate.AbstractButton || focused instanceof ControlsTemplate.ComboBox || focused instanceof ControlsTemplate.Slider || focused instanceof ControlsTemplate.SpinBox)return true
        }
        return false
    }
    property bool typing:window.modalOpen || !!window.contextMenu || hasInputFocus(activeFocusItem)
    property real lastAudibleVolume: 70
    property bool loading: true
    property string status: ""
    property int sidebarWidth: compact ? (frosted ? 52 : 60) : small ? (frosted ? 66 : 72) : frosted ? 214 : width<=1150 ? 190 : 224
    property int contentTop:frosted ? (mobile ? 23 : small ? 25 : 28) : mobile ? 22 : width<=1150 ? 28 : 35
    property int scrollbarOffset:frosted ? (compact ? 12 : mobile ? 16 : small ? 22 : 28) : contentMargin
    readonly property var settingsPage:settingsHost.item
    readonly property var localPage:localHost.item
    readonly property var historyPage:historyHost.item
    readonly property var contentViewport:settingsOpen ? settingsPage : page==="local" ? localPage : page==="history" ? historyPage : feed
    property bool contentScrolls:false
    function updateContentOverflow(){if(contentViewport)contentScrolls=contentViewport.contentHeight>contentViewport.height}
    onContentViewportChanged:Qt.callLater(window.updateContentOverflow)
    Connections {
        target:window.contentViewport
        function onContentHeightChanged(){Qt.callLater(window.updateContentOverflow)}
        function onHeightChanged(){Qt.callLater(window.updateContentOverflow)}
    }
    property int contentRightMargin:frosted ? shellInset+(compact ? 12 : mobile ? 16 : small ? 22 : 28)+1+(contentScrolls ? 6 : 0) : (reserveQueue ? queueWidth+contentMargin : contentMargin)+(contentScrolls ? 6 : 0)
    property int contentMargin: frosted ? (mobile ? 8 : 12)+(compact ? 12 : mobile ? 16 : small ? 22 : 28)+1 : compact ? 14 : mobile ? 18 : width>=1600 ? 55 : width>1150 ? 42 : width>1000 ? 28 : 24
    property int cardGap: frosted ? (mobile ? 12 : 16) : mobile ? 12 : width>=1600 ? 20 : width>1150 ? 16 : 14
    property int cardColumns:mobile ? 2 : frosted ? (width>=1600 ? (queueOpen ? 5 : 6) : small || queueOpen ? 3 : 4) : reserveQueue && width<=1150 ? 2 : width>=1600 ? 6 : width>1150 ? 5 : 4
    function cardWidth(available){return mobile ? (frosted ? 125 : 130) : (available-(cardColumns-1)*cardGap)/cardColumns}
    property int queueWidth:width>760 ? (frosted ? 314 : 330) : Math.min(frosted ? 340 : 360,width-sidebarWidth-shellInset*2)
    property bool hideHeroArt:width<=1000 || width<=1150 && queueOpen
    property var featured: {
        let first={},fallback={}
        for(let section of sections)for(let item of section.items) {
            if(item.kind==="navigation")continue
            if(!first.title)first=item
            if(/супермикс|supermix/i.test(item.title))return item
            if(!fallback.title && (item.kind==="playlist" || item.kind==="album"))fallback=item
        }
        return fallback.title ? fallback : first
    }
    function time(seconds) { let n = Math.max(0, Math.floor(seconds || 0)); return Math.floor(n / 60) + ":" + (n % 60 < 10 ? "0" : "") + n % 60 }
    function saveQueuePlaylist() {playlistDialog.ensure().show("create","queue")}
    function showPlaylist(operation,source){playlistDialog.ensure().show(operation,source)}
    function showClearHistory(){historyPage.confirming=true}
    function showSleepTimer(){sleepDialog.open()}
    function addMusicFolder(){folderDialog.open()}
    function createPlaylistForChoice() {contentsDialog.item.retainForCreation=true;contentsDialog.close();playlistDialog.ensure().show("create","choice")}
    function openDetails(item,artist,album){
        if(!item?.key && item!==current)return
        closeExpanded()
        let args={key:item===current ? "current" : item.key,generation:String(vm.playbackGeneration || "0"),album:!!album}
        if(artist!==undefined)args.artist=artist
        backend.command("details",args)
    }
    Binding {target:Theme;property:"windowExposed";value:window.visible && window.visibility!==Window.Minimized}
    function perform(item) { backend.command(item.opensPlayback ? "play" : "browse", {key: item.key}) }
    function addToPlaylist(key) {if(!vm.authenticated){closeExpanded();backend.command("settings");return}backend.command("playlist-pick",{key:key})}
    function toggleLike(){if(!vm.authenticated){backend.command("settings");return}backend.command("like",{liked:!current.liked,id:current.id,generation:vm.playbackGeneration})}
    Connections {
        target: backend
        function onWindowRequested(action) { if(action==="close-private") {window.expanded=false;multiDialog.close();statsDialog.close();shareDialog.close();playlistDialog.close();contentsDialog.close();sleepDialog.close()} else if(action==="sleep-saved")sleepDialog.close(); else if(action==="playlist-contents") {if(playlistDialog.showing && playlistDialog.item?.source==="choice")playlistDialog.close();contentsDialog.ensure().show()} else if(action==="playlist-contents-saved") contentsDialog.close(); else if(action==="playlist-saved") {if(playlistDialog.item?.source==="choice")contentsDialog.close();playlistDialog.close()} else if(action==="share-opened")shareDialog.close(); else if(action==="share") shareDialog.open(); else if(action==="quit") window.close(); else if(action==="raise") {if(window.visibility===Window.Minimized || !window.visible)window.showNormal();window.raise();window.requestActivate()} }
        function onFeedReset() {window.dismissContextMenus();Qt.callLater(function() { feed.reset() }) }
        function onStateChanged() {
            let next = backend.state
            const pageOwner=String(next.pageGeneration || "0")
            if(playlistDialog.showing && playlistDialog.item?.generation!==pageOwner)playlistDialog.close()
            if(contentsDialog.showing && contentsDialog.item.pageGeneration!==pageOwner)contentsDialog.close()
            let targetPage=next.page || "home"
            const changed = window.page!==targetPage
            if (changed) {
                window.dismissContextMenus()
                if(window.queueOverlay)window.queueOpen=false
                window.page=targetPage
            }
            // Animate navigation once. A network response must not fade the page again.
            if (window.canAnimate && changed)
                pageEnter.restart()
            window.heading = ((next.page==="collection" || next.page==="track") ? next.title : Theme.t(next.title)) || Theme.t("Для тебя")
            window.loading = next.loading || false
            window.status = Theme.t(next.status) || ""
            if (next.volume > 0) window.lastAudibleVolume = next.volume
        }
    }
    Shortcut { sequence: "Alt+Left"; enabled: !window.modalOpen && !!window.vm.canGoBack; onActivated: backend.command("back") }
    Shortcut { sequence: "Alt+Right"; enabled: !window.modalOpen && !!window.vm.canGoForward; onActivated: backend.command("forward") }
    Shortcut { sequences: ["Space","Shift+Space"]; autoRepeat:false; enabled: !window.typing && !window.multiGuest && !!window.current.title; onActivated: backend.command("toggle") }
    function focusSearch(){
        if(queueOverlay)queueOpen=false
        search.forceActiveFocus(Qt.ShortcutFocusReason)
        search.selectAll()
    }
    Shortcut { sequences: ["Ctrl+K","Meta+K","Ctrl+Shift+K","Meta+Shift+K"]; enabled:!window.modalOpen && !window.expanded; onActivated: window.focusSearch() }
    Shortcut { sequence: "Ctrl+F"; enabled:!window.modalOpen && !window.expanded; onActivated: window.focusSearch() }
    Shortcut { sequences: ["R","Shift+R"]; autoRepeat:false; enabled: !window.typing; onActivated: backend.command("repeat") }
    Shortcut { sequences: ["M","Shift+M"]; autoRepeat:false; enabled: !window.typing; onActivated: backend.command("volume", {value:window.vm.volume > 0 ? 0 : window.lastAudibleVolume}) }
    Shortcut { sequences: ["Left","Shift+Left"]; enabled: !window.typing && !window.multiGuest && !!window.vm.duration; onActivated: backend.command("seek", {value:Math.max(0,window.vm.position - 5),generation:String(window.vm.playbackGeneration || "0")}) }
    Shortcut { sequences: ["Right","Shift+Right"]; enabled: !window.typing && !window.multiGuest && !!window.vm.duration; onActivated: backend.command("seek", {value:Math.min(window.vm.duration,window.vm.position + 5),generation:String(window.vm.playbackGeneration || "0")}) }
    Shortcut { sequence: "Escape"; autoRepeat:false; enabled:!window.modalOpen && !window.contextMenu && !search.inputMethodComposing
        onActivated:{
            if(window.expanded)window.closeExpanded(Qt.ShortcutFocusReason)
            else if(window.queueOpen)window.queueOpen=false
            else if(search.activeFocus)search.focus=false
        } }
    Shortcut {sequences:["Return","Enter"];context:Qt.ApplicationShortcut;autoRepeat:false;enabled:!folderDialog.visible && window.activeFocusItem instanceof ControlsTemplate.AbstractButton && !(window.activeFocusItem instanceof ControlsTemplate.MenuItem) && window.activeFocusItem.visible && window.activeFocusItem.enabled;onActivated:window.activeFocusItem.click()}
    Item {
        id:scene
        anchors.fill:parent
        layer.enabled:window.modalOpen
        layer.effect:MultiEffect {blurEnabled:true;blurMax:16;blur:.5;autoPaddingEnabled:false}
    Item {
        id:browserScene;objectName:"browserScene";anchors.fill:parent;visible:!window.expanded
    AmbientBackdrop {anchors.fill:parent;visible:window.frosted && !window.expanded}
    component NavItem: Button {
        id: nav
        property string glyph: "home"
        property bool selected: false
        property int count: 0
        Item {anchors.right:parent.right;anchors.rightMargin:14;anchors.verticalCenter:parent.verticalCenter;visible:nav.count>0 && !window.small;width:countLabel.implicitWidth+(window.frosted ? 14 : 0);height:countLabel.implicitHeight+(window.frosted ? 6 : 0)
            Rectangle {anchors.fill:parent;radius:12;color:Qt.alpha(Theme.accent,.15);visible:window.frosted}
            T {id:countLabel;anchors.centerIn:parent;text:nav.count;font.pixelSize:10;color:Theme.muted}
        }
        height:sidebar.dense ? 34 : window.compact ? 41 : window.small ? 45 : window.height<=760 ? 37 : 45; width:parent.width
        leftPadding:window.small ? 0 : 14; rightPadding:window.small ? 0 : 14
        icon.source: "qrc:/icons/" + glyph + ".svg"
        icon.width: 19; icon.height: 19
        icon.color: selected ? (window.frosted ? Theme.text : Theme.accent) : hovered ? "#e4e1ed" : Theme.muted
        display: window.small ? AbstractButton.IconOnly : AbstractButton.TextBesideIcon
        spacing:window.small ? 0 : 13
        contentItem: IconLabel { spacing:nav.spacing; display:nav.display; alignment:window.small ? Qt.AlignCenter : Qt.AlignLeft; icon:nav.icon; text:nav.text; font:nav.font; color:nav.palette.buttonText }
        font.family:Theme.fontFamily; font.pixelSize: 13; font.weight:Font.Medium
        palette.buttonText: selected ? (window.frosted ? Theme.text : Theme.accent) : hovered ? "#e4e1ed" : Theme.muted
        background:Rectangle {
            radius:window.frosted ? (window.compact ? 9 : 12) : 9
            color:nav.selected ? Qt.alpha(Theme.accent,.09) : nav.hovered ? "#05ffffff" : "transparent"
            Behavior on color { enabled:window.canAnimate; ColorAnimation { duration:130 } }
            gradient:window.frosted && nav.selected ? selectedGlass : null
            Gradient {id:selectedGlass;orientation:Gradient.Horizontal;GradientStop {position:0;color:Qt.alpha(Theme.accent,.31)}GradientStop {position:1;color:Qt.alpha(Theme.accent,.1)}}
            Rectangle {visible:window.frosted && nav.selected;x:0;y:13;width:3;height:Math.max(0,parent.height-26);radius:3;color:Theme.accent}
        }
        Rectangle {anchors.fill:parent;anchors.margins:-6;radius:(window.frosted ? (window.compact ? 9 : 12) : 9)+6;color:"transparent";border.width:2;border.color:Theme.accent;visible:nav.visualFocus}
        UiToolTip {visible:nav.hovered && window.small;text:nav.text}
    }

    Item {
        anchors.fill:parent;opacity:window.expanded ? 0 : 1;enabled:!window.expanded
    Rectangle {
        id: sidebar
        anchors.left: parent.left; anchors.top: parent.top; anchors.bottom: player.top
        anchors.leftMargin:window.shellInset;anchors.topMargin:window.shellInset;anchors.bottomMargin:window.frosted ? (window.mobile ? 8 : 12) : 0
        width: window.sidebarWidth; color: Theme.panel;radius:window.frosted ? 20 : 0;border.width:window.frosted ? 1 : 0;border.color:Theme.glassEdge
        Rectangle {visible:!window.frosted; anchors.right: parent.right; width: 1; height: parent.height; color: Theme.line }
        readonly property real sidePadding:window.frosted ? (window.compact ? 4 : window.small ? 7 : 14) : window.compact ? 5 : window.small ? 9 : window.width<=1150 ? 12 : 18
        readonly property real edgeInset:window.frosted ? 1 : 0
        readonly property bool dense:height<570
        readonly property real topPadding:dense ? 12 : window.frosted ? (window.height<=620 ? 15 : window.compact ? 18 : window.small ? 23 : 28) : window.height<=540 && !window.compact ? 13 : window.small ? 23 : window.height<=760 ? 20 : 32
        readonly property real bottomPadding:window.frosted ? edgeInset+(window.compact ? 10 : window.small ? 14 : 17) : window.small ? 12 : 18
        readonly property real brandGap:dense ? 14 : window.frosted ? (window.height<=620 ? 15 : window.compact ? 25 : window.small ? 28 : 42) : window.height<=540 && !window.compact ? 14 : window.small ? 30 : window.height<=760 ? 24 : 36
        readonly property real navGap:dense ? 3 : window.frosted ? (window.height<=620 ? 3 : window.compact ? 5 : 7) : 5
        readonly property real labelGap:window.height<=760 ? 10 : 15
        readonly property real dividerGap:dense ? 9 : window.frosted ? (window.height<=620 ? 13 : 24) : window.small ? 18 : window.height<=760 ? 14 : 19
        UiScrollView {
            anchors.fill:parent;anchors.bottomMargin:sidebarBottom.height+sidebar.bottomPadding+6
            focusPolicy:Qt.NoFocus
        contentItem:Flickable {
            id:sidebarScroll;objectName:"sidebarScroll"
            contentWidth:width;contentHeight:Math.max(height,sidebarNav.y+sidebarNav.implicitHeight+6)
            clip:true;boundsBehavior:Flickable.StopAtBounds
            onHeightChanged:Qt.callLater(revealFocus)
            function revealFocus(){
                const target=window.activeFocusItem
                if(!target)return
                let ancestor=target
                while(ancestor && ancestor!==sidebarBody)ancestor=ancestor.parent
                if(!ancestor)return
                const top=target.mapToItem(sidebarBody,0,0).y-6,bottom=top+target.height+12
                if(top<contentY)contentY=Math.max(0,top)
                else if(bottom>contentY+height)contentY=Math.min(Math.max(0,contentHeight-height),bottom-height)
            }
            Connections {target:window;function onActiveFocusItemChanged(){Qt.callLater(sidebarScroll.revealFocus)}}
            Item {
                id:sidebarBody;width:sidebarScroll.width;height:sidebarScroll.contentHeight
                Button {
                    id:brandButton;objectName:"homeBrand";Accessible.name:Theme.t("neisora — главная")
                    x:window.small ? sidebarNav.x : window.frosted ? sidebarNav.x+12 : sidebarNav.x+14
                    y:sidebar.topPadding+sidebar.edgeInset
                    width:window.small ? sidebarNav.width : sidebarNav.width-28;height:brandLabel.implicitHeight;padding:0
                    contentItem:Wordmark {id:brandLabel;compact:window.small;horizontalAlignment:window.small ? Text.AlignHCenter : Text.AlignLeft;font.pixelSize:window.compact ? (window.frosted ? 25 : 26) : 29;font.weight:Theme.cssWeight(650);font.letterSpacing:-1.6}
                    background:Item {}
                    Rectangle {anchors.fill:parent;anchors.margins:-6;color:"transparent";border.width:2;border.color:Theme.accent;visible:brandButton.visualFocus}
                    onClicked:{backend.command("home")}
                }
                Column {
                    id:sidebarNav
                    x:sidebar.sidePadding+sidebar.edgeInset;y:brandButton.y+brandButton.height+sidebar.brandGap
                    width:sidebar.width-2*sidebar.sidePadding-(window.frosted ? 2 : 1);spacing:0
                    T {x:14;height:implicitHeight+sidebar.labelGap;text:Theme.t("ТВОЯ МУЗЫКА");font.pixelSize:window.frosted ? 8 : 9;font.weight:Font.DemiBold;font.letterSpacing:window.frosted ? 2 : 1.8;color:Theme.navLabelColor;visible:!window.small}
                    Column {width:parent.width;spacing:sidebar.navGap
                        NavItem {text:Theme.t("Для тебя");selected:!window.settingsOpen && window.page==="home";glyph:"home";onClicked:{backend.command("home")}}
                        NavItem {text:Theme.t("Обзор");selected:!window.settingsOpen && window.page==="overview";glyph:"explore";onClicked:{backend.command("overview")}}
                        NavItem {text:Theme.t("Миксы");selected:!window.settingsOpen && window.page==="mixes";glyph:"mixes";onClicked:{backend.command("mixes")}}
                        NavItem {objectName:"libraryNavigation";text:Theme.t("Медиатека");selected:!window.settingsOpen && window.page==="library";glyph:"library";onClicked:{backend.command("library",{category:"playlists"})}}
                    }
                    Item {width:parent.width;height:sidebar.dividerGap*2+1
                        Rectangle {x:window.small ? (window.frosted ? 4 : 7) : window.frosted ? 12 : 14;y:sidebar.dividerGap;width:parent.width-x*2;height:1;color:Theme.line}
                    }
                    T {x:14;height:implicitHeight+sidebar.labelGap;text:Theme.t("КОЛЛЕКЦИЯ");font.pixelSize:window.frosted ? 8 : 9;font.weight:Font.DemiBold;font.letterSpacing:window.frosted ? 2 : 1.8;color:Theme.navLabelColor;visible:!window.small}
                    Column {width:parent.width;spacing:sidebar.navGap
                        NavItem {objectName:"likedNavigation";text:Theme.t("Мне нравится");glyph:"heart";selected:!window.settingsOpen && window.page==="liked";onClicked:{backend.command(window.vm.authenticated ? "liked" : "settings")}}
                        NavItem {objectName:"statisticsNav";text:Theme.t("Статистика");glyph:"chart";selected:statsDialog.showing;onClicked:statsDialog.open()}
                        NavItem {text:Theme.t("История");glyph:"history";selected:!window.settingsOpen && window.page==="history";onClicked:{backend.command("history")}}
                        NavItem {text:Theme.t("На устройстве");glyph:"folder-open";selected:!window.settingsOpen && window.page==="local";onClicked:{backend.command("local")}}
                        NavItem {objectName:"queueNavigation";text:Theme.t("Очередь");glyph:"queue";count:window.vm.queueCount || 0;selected:window.queueOpen;onClicked:window.queueOpen=!window.queueOpen}
                    }
                }

            }
        }
        }
        Column {
            id:sidebarBottom
            x:sidebarNav.x;width:sidebarNav.width;spacing:16
            anchors.bottom:parent.bottom;anchors.bottomMargin:sidebar.bottomPadding
            NavItem {
                objectName:"multiNavigation";text:"MultiListening";glyph:"headphones"
                count:(window.vm.multi?.role==="host" || window.multiGuest) ? (window.vm.multi?.members?.length || 0) : 0
                selected:multiDialog.showing || (window.vm.multi?.role==="host") || window.multiGuest
                onClicked:window.showMulti()
            }
            UpdateBanner {
                id:updateBanner;objectName:"updateBanner"
                width:parent.width
                compact:window.small
                model:window.vm.updates || ({})
                onClicked:window.showUpdates()
            }
            NavItem {
                objectName:"settingsNavigation";text:Theme.t("Настройки");glyph:"settings"
                selected:window.settingsOpen
                onClicked:{if(window.queueOverlay)window.queueOpen=false;backend.command("settings")}
            }
            T {x:14;visible:!window.small && sidebar.height>=600;text:"neisora · " + (window.vm.version || "2.0");font.pixelSize:10;color:Theme.muted;opacity:.5}
        }
    }
    Rectangle {
        id: topbar
        anchors.left: sidebar.right; anchors.right: parent.right; anchors.top: parent.top
        anchors.leftMargin:window.frosted ? (window.mobile ? 8 : 12) : 0;anchors.rightMargin:window.shellInset;anchors.topMargin:window.shellInset
        height:window.frosted ? (window.mobile ? 58 : 64) : window.mobile ? 65 : 81;color:window.frosted ? Theme.panel : "transparent";radius:window.frosted ? 18 : 0;border.width:window.frosted ? 1 : 0;border.color:Theme.glassEdge
        Rectangle {visible:!window.frosted;anchors.left:parent.left;anchors.right:parent.right;anchors.bottom:parent.bottom;height:1;color:"#04ffffff"}
        RowLayout {
            anchors.fill:parent;anchors.bottomMargin:1
            anchors.leftMargin:window.frosted ? (window.compact ? 7 : window.mobile ? 11 : 19) : window.compact ? 8 : window.mobile ? 12 : window.small ? 16 : 26
            anchors.rightMargin:anchors.leftMargin
            spacing:window.frosted ? (window.mobile ? 5 : 12) : window.compact ? 4 : window.mobile ? 6 : window.small ? 10 : 17
            RowLayout {visible:!window.mobile;spacing:5
                IconButton {text:Theme.t("Назад");glyph:"chevron-left";iconSize:19;enabled:!window.modalOpen && !!window.vm.canGoBack;onClicked:backend.command("back")}
                IconButton {text:Theme.t("Вперёд");glyph:"chevron-right";iconSize:19;enabled:!window.modalOpen && !!window.vm.canGoForward;onClicked:backend.command("forward")}
            }
            TextField {
                id:search;objectName:"musicSearch";Accessible.name:Theme.t("Поиск музыки")
                Layout.fillWidth:window.small;Layout.maximumWidth:window.small ? 420 : window.frosted ? 380 : 360
                Layout.preferredWidth:window.frosted ? 380 : 360;Layout.minimumWidth:0;Layout.preferredHeight:window.frosted ? (window.mobile ? 34 : 38) : window.mobile ? 35 : 37
                T {objectName:"searchPlaceholder";x:search.leftPadding;y:(search.height-height)/2;width:Math.max(0,search.width-search.leftPadding-search.rightPadding);text:width<195 ? Theme.t("Поиск музыки") : Theme.t("Поиск или ссылка YouTube");font:search.font;color:search.placeholderTextColor;visible:!search.text.length && !search.preeditText.length;clip:true;elide:Text.ElideRight}
                font.family:Theme.fontFamily;font.pixelSize:window.compact ? 11 : 12
                color:Theme.text;placeholderTextColor:window.frosted ? Theme.muted : "#656672"
                leftPadding:window.compact ? 33 : 41;rightPadding:searchClear.visible ? 36 : window.mobile ? (window.compact ? 10 : 13) : 44;selectByMouse:true;selectionColor:Theme.accent
                background:Rectangle {radius:window.frosted ? 22 : 9;color:window.frosted ? Qt.alpha(Theme.background,.35) : Qt.alpha(Theme.text,.016);border.width:1;border.color:search.activeFocus ? Theme.accent : window.frosted ? Theme.glassEdge : Qt.alpha(Theme.text,.035)}
                IconLabel {x:window.compact ? 10 : 13;anchors.verticalCenter:parent.verticalCenter;width:17;height:17;icon.source:"qrc:/icons/search.svg";icon.width:17;icon.height:17;icon.color:"#62636f"}
                IconButton {
                    id:searchClear;objectName:"clearMusicSearch"
                    anchors.right:parent.right;anchors.rightMargin:4;anchors.verticalCenter:parent.verticalCenter
                    visible:search.text.length>0 && !search.inputMethodComposing
                    implicitWidth:27;iconSize:15;glyph:"close";text:Theme.t("Очистить поиск")
                    onClicked:{search.clear();search.forceActiveFocus()}
                }
                Rectangle {visible:!window.mobile && !searchClear.visible;anchors.right:parent.right;anchors.rightMargin:12;anchors.verticalCenter:parent.verticalCenter;width:20;height:18;radius:4;color:"transparent";border.width:1;border.color:Qt.alpha(Theme.text,.05)
                    T {anchors.centerIn:parent;text:"↵";font.pixelSize:12;color:"#62636f"}
                }
                onAccepted:if(text.trim()){if(window.queueOverlay)window.queueOpen=false;if(text.trim().startsWith("neisora://listen/"))multiDialog.ensure().joinLink(text.trim());else backend.command("search",{query:text.trim()})}
            }
            Item {
                Layout.fillWidth:true;Layout.fillHeight:true
                Layout.preferredWidth:window.mobile ? 30 : 0;Layout.minimumWidth:window.mobile ? 10 : 8;Layout.maximumWidth:window.mobile ? 30 : Infinity
                DragHandler {target:null;onActiveChanged:if(active)window.startWindowMove(parent.mapToGlobal(centroid.position.x,centroid.position.y))}
                TapHandler {onDoubleTapped:window.toggleMaximized()}
            }
            IconButton {implicitWidth:window.compact ? 29 : 32;glyph:"refresh";iconSize:16;text:Theme.t("Обновить");onClicked:backend.command(window.settingsOpen ? "settings" : "refresh")}
            RowLayout {spacing:5
                IconButton {implicitWidth:window.compact ? 27 : 25;implicitHeight:30;buttonRadius:6;glyph:"minimize";iconSize:14;text:Theme.t("Свернуть");onClicked:window.showMinimized()}
                IconButton {implicitWidth:window.compact ? 27 : 25;implicitHeight:30;buttonRadius:6;glyph:window.visibility===Window.Maximized ? "restore" : "maximize";iconSize:13;text:window.visibility===Window.Maximized ? Theme.t("Восстановить размер окна") : Theme.t("Развернуть");onClicked:window.toggleMaximized()}
                IconButton {implicitWidth:window.compact ? 27 : 25;implicitHeight:30;buttonRadius:6;glyph:"close";iconSize:16;text:Theme.t("Закрыть");onClicked:window.close()}
            }
        }
    }

    Rectangle {
        visible:window.frosted
        anchors.left:sidebar.right;anchors.right:window.frosted && window.reserveQueue ? queuePanel.left : parent.right;anchors.top:topbar.bottom;anchors.bottom:player.top
        anchors.leftMargin:window.mobile ? 8 : 12;anchors.rightMargin:window.shellInset;anchors.topMargin:window.mobile ? 8 : 12;anchors.bottomMargin:window.mobile ? 8 : 12
        radius:window.mobile ? 16 : 20;border.width:1;border.color:Theme.line
        gradient:Gradient {GradientStop {position:0;color:Qt.alpha(Theme.surface,.62)}GradientStop {position:1;color:Qt.alpha(Theme.background,.65)}}
    }
    FeedView {
        opacity:window.pageProgress
        transform:Translate {y:14*(1-window.pageProgress)}
        id:feed;app:window;enabled:!window.queueOverlay
        visible:window.page!=="local" && window.page!=="history" && !window.settingsOpen
        anchors.left:sidebar.right;anchors.right:window.frosted && window.reserveQueue ? queuePanel.left : parent.right
        anchors.top:topbar.bottom;anchors.bottom:player.top
        anchors.topMargin:window.frosted ? (window.mobile ? 8 : 12) : 0;anchors.bottomMargin:window.frosted ? (window.mobile ? 8 : 12) : 0
        anchors.leftMargin:window.contentMargin;anchors.rightMargin:window.contentRightMargin
    }
    // Keep filters and scroll when navigating back. Pages that have never
    // been visited should have no live controls or backend connections.
    component PageHost: Loader {
        enabled:!window.queueOverlay
        active:false
        onVisibleChanged:if(visible)active=true
        Component.onCompleted:if(visible)active=true
    }
    PageHost {
        opacity:window.pageProgress
        transform:Translate {y:14*(1-window.pageProgress)}
        id:historyHost;sourceComponent:HistoryPage {app:window}
        anchors.left:sidebar.right;anchors.right:window.frosted && window.reserveQueue ? queuePanel.left : parent.right
        anchors.top:topbar.bottom;anchors.bottom:player.top
        anchors.topMargin:window.frosted ? (window.mobile ? 8 : 12) : 0;anchors.bottomMargin:window.frosted ? (window.mobile ? 8 : 12) : 0
        anchors.leftMargin:window.contentMargin;anchors.rightMargin:window.contentRightMargin
        visible:window.page==="history" && !window.settingsOpen
    }
    PageHost {
        opacity:window.pageProgress
        transform:Translate {y:14*(1-window.pageProgress)}
        id:localHost;sourceComponent:LocalPage {app:window}
        anchors.left: sidebar.right; anchors.right: window.frosted && window.reserveQueue ? queuePanel.left : parent.right
        anchors.top: topbar.bottom; anchors.bottom: player.top
        anchors.topMargin:window.frosted ? (window.mobile ? 8 : 12) : 0;anchors.bottomMargin:window.frosted ? (window.mobile ? 8 : 12) : 0
        anchors.leftMargin: window.contentMargin; anchors.rightMargin:window.contentRightMargin
        visible: window.page === "local" && !window.settingsOpen
    }
    PageHost {
        id:settingsHost
        sourceComponent:SettingsPage {objectName:"settingsPage";app:window}
        opacity:window.pageProgress
        transform:Translate {y:14*(1-window.pageProgress)}
        anchors.left: sidebar.right; anchors.right: window.frosted && window.reserveQueue ? queuePanel.left : parent.right
        anchors.top: topbar.bottom; anchors.bottom: player.top
        anchors.topMargin:window.frosted ? (window.mobile ? 8 : 12) : 0;anchors.bottomMargin:window.frosted ? (window.mobile ? 8 : 12) : 0
        anchors.leftMargin: window.contentMargin; anchors.rightMargin:window.contentRightMargin
        visible: window.settingsOpen
    }
    Rectangle {
        anchors.left:sidebar.right;anchors.right:queuePanel.left
        anchors.top:topbar.bottom;anchors.bottom:player.top
        visible:window.queueOverlay
        z:1;color:"#80000000"
        MouseArea {anchors.fill:parent;onClicked:window.queueOpen=false}
    }
    Rectangle {
        id: queuePanel
        anchors.right: parent.right; anchors.top: topbar.bottom; anchors.bottom: player.top
        anchors.rightMargin:window.shellInset;anchors.topMargin:window.frosted ? (window.mobile ? 8 : 12) : 0;anchors.bottomMargin:window.frosted ? (window.mobile ? 8 : 12) : 0
        property real reveal:window.queueOpen ? 1 : 0
        Behavior on reveal {id:queueBehavior;enabled:Theme.motion;NumberAnimation {id:queueReveal;duration:Theme.enterDuration;onDurationChanged:if(duration===0 && running)complete();easing.type:Easing.OutCubic}}
        opacity:reveal
        transform:Translate {x:Theme.motion ? (1-queuePanel.reveal)*22 : 0}
        enabled:window.queueOpen
        z:2;width: window.queueWidth;visible:window.queueOpen || reveal>0;color:!window.frosted ? Theme.surface : window.reserveQueue ? Theme.panel : Qt.rgba(Theme.surface.r,Theme.surface.g,Theme.surface.b,.96);radius:window.frosted ? 20 : 0;border.width:window.frosted ? 1 : 0;border.color:Theme.glassEdge
        Rectangle {visible:!window.frosted; width: 1; height: parent.height; color: Theme.line }
        Loader {
            id:queueHost
            anchors.fill:parent
            active:queuePanel.visible
            sourceComponent:QueuePanel {app:window}
            onLoaded:Qt.callLater(function(){if(item)item.revealSelection()})
        }
    }
    Rectangle {
        id: player
        readonly property real edgePadding:window.frosted ? (window.compact ? 11 : window.mobile ? 15 : window.small ? 17 : 25) : window.compact ? 10 : window.mobile ? 14 : window.small ? 16 : window.width<=1150 ? 20 : 28
        readonly property real columnGap:window.compact ? 8 : window.mobile ? 12 : window.frosted ? (window.small ? 12 : 20) : window.small ? 12 : Math.max(12,Math.min(35,window.width*.022))
        readonly property real columnSpace:width-edgePadding*2-columnGap*2
        readonly property real controlsWidth:window.small ? Math.max(235,(columnSpace-160)*1.1/2.1) : 420
        readonly property real infoWidth:window.mobile ? width-edgePadding*2-columnGap-playerOptions.width : window.small ? columnSpace-160-controlsWidth : (columnSpace-controlsWidth)/2
        anchors.left: parent.left; anchors.right: parent.right; anchors.bottom: parent.bottom
        anchors.leftMargin:window.shellInset;anchors.rightMargin:window.shellInset;anchors.bottomMargin:window.shellInset
        height:window.compact ? 156 : window.mobile ? 148 : window.frosted ? 104 : 102;color:Theme.panel;radius:window.frosted ? 21 : 0;border.width:window.frosted ? 1 : 0;border.color:Theme.glassEdge
        Rectangle {visible:!window.frosted; width: parent.width; height: 1; color: Theme.line }
        RowLayout {
            x:player.edgePadding;y:window.mobile ? 11+(50-height)/2 : (parent.height-height)/2
            objectName:"currentTrackInfo"
            width:Math.max(0,Math.min(player.infoWidth,implicitWidth));spacing:window.compact ? 7 : window.small ? 9 : 13
            Button {
                id:coverButton;objectName:"playerCoverButton";Accessible.name:Theme.t("Открыть экран трека")
                Layout.preferredWidth:window.compact ? 36 : window.small ? 44 : 54;Layout.preferredHeight:Layout.preferredWidth
                Layout.minimumWidth:Layout.preferredWidth;Layout.maximumWidth:Layout.preferredWidth
                padding:0;horizontalPadding:0;enabled:!!window.current.title;opacity:enabled ? 1 : .35
                background:Item {}
                contentItem:Cover {id:playerArt;outlineWidth:window.frosted ? 1 : 0;outlineColor:Theme.line;radius:window.frosted ? 12 : 8;color:window.current.source==="local" ? Theme.mix(Theme.text,Qt.color("#202029"),.04) : "#202029";placeholderSize:window.current.source==="local" ? 20 : 24;placeholderColor:window.current.source==="local" ? Theme.muted : "#6e617e";imageKey:window.current.image || "";pixelSize:64}
                Rectangle {anchors.fill:parent;anchors.margins:-6;radius:playerArt.radius+6;color:"transparent";border.width:2;border.color:Theme.accent;visible:coverButton.visualFocus}
                HoverHandler {cursorShape:coverButton.enabled ? Qt.PointingHandCursor : Qt.ArrowCursor}
                onClicked:window.openExpanded(coverButton)
            }
            ColumnLayout {objectName:"currentTrackMetadata";Layout.fillWidth:true;Layout.minimumWidth:0;Layout.maximumWidth:implicitWidth;spacing:5
                Button {
                    id:titleButton;objectName:"playerTitleButton";Layout.fillWidth:true;Layout.minimumWidth:0;padding:0;horizontalPadding:0
                    text:window.current.title || Theme.t("Найди свой следующий трек")
                    background:Item {}
                    contentItem:T {text:titleButton.text;font.pixelSize:window.compact ? 12 : 13;font.weight:Theme.cssWeight(550)}
                    Rectangle {anchors.fill:parent;anchors.margins:-6;color:"transparent";border.width:2;border.color:Theme.accent;visible:titleButton.visualFocus}
                    HoverHandler {cursorShape:Qt.PointingHandCursor}
                    onClicked:window.current.title ? window.openDetails(window.current) : window.focusSearch()
                }
                ArtistCredit {Layout.fillWidth:true;Layout.minimumWidth:0;app:window;entry:window.current;pixelSize:window.compact ? 10 : 11}
            }
            IconButton {objectName:"likeToggle";implicitWidth:window.compact ? 28 : 32;implicitHeight:32;Layout.leftMargin:window.compact ? 0 : 3;Layout.minimumWidth:implicitWidth;Layout.maximumWidth:implicitWidth;glyph:window.current.liked ? "heart-filled" : "heart";text:window.current.liked ? Theme.t("Убрать отметку нравится") : Theme.t("Мне нравится");selected:!!window.current.liked;selectedBackground:false;visible:!!window.current.title && window.current.source!=="local";enabled:!window.vm.likeBusy;onClicked:window.toggleLike()}
            IconButton {objectName:"shareCurrentButton";implicitWidth:window.width<=480 ? 28 : 32;implicitHeight:32;Layout.minimumWidth:implicitWidth;Layout.maximumWidth:implicitWidth;glyph:"share";text:Theme.t("Поделиться");visible:!!window.current.title && window.current.source!=="local";onClicked:backend.command("share",{key:"current",generation:window.vm.playbackGeneration})}
        }
        GridLayout {
            id:playbackControls;columns:window.mobile ? 2 : 1
            x:window.mobile ? player.edgePadding : player.edgePadding+player.infoWidth+player.columnGap;y:window.mobile ? (parent.height+50+(window.compact ? 5 : 8)-height)/2 : (parent.height-height)/2
            width:window.mobile ? parent.width-player.edgePadding*2 : player.controlsWidth;columnSpacing:window.compact ? 9 : 15;rowSpacing:9
            RowLayout { Layout.alignment: Qt.AlignHCenter; spacing:window.compact ? 6 : window.mobile ? 12 : 17
                IconButton {implicitWidth:window.mobile ? 28 : 24;implicitHeight:window.mobile ? 32 : 24;padding:0;iconSize:19;glyph:"shuffle";text:Theme.t("Перемешать");selected:!!window.vm.shuffled;selectedBackground:false;busy:!!window.vm.shuffleBusy;enabled:!window.multiGuest && !window.vm.shuffleBusy && (window.vm.queueCount || 0) > 1 && !window.vm.dynamic; onClicked: backend.command("shuffle") }
                IconButton {implicitWidth:window.mobile ? 28 : 24;implicitHeight:window.mobile ? 32 : 24;padding:0;iconSize:19;glyph: "previous"; text: Theme.t("Предыдущий трек"); enabled: !window.multiGuest && !!window.current.title; onClicked: backend.command("previous") }
                IconButton { objectName:"playToggle";prominent:true;brightenOnHover:true;implicitWidth:window.frosted ? (window.mobile ? 36 : 41) : 35;implicitHeight:implicitWidth;padding:0;iconSize:20; busy:!!window.vm.resolving || !!window.vm.buffering || !!window.vm.queueLoading; glyph: window.vm.paused || !window.vm.active ? "play-filled" : "pause-filled"; text: window.vm.paused || !window.vm.active ? Theme.t("Продолжить") : Theme.t("Пауза"); enabled: !window.multiGuest && !!window.current.title && !window.vm.resolving && !window.vm.queueLoading; onClicked: backend.command("toggle") }
                IconButton {implicitWidth:window.mobile ? 28 : 24;implicitHeight:window.mobile ? 32 : 24;padding:0;iconSize:19;glyph: "next"; text: Theme.t("Следующий трек"); enabled: !window.multiGuest && !!window.current.title; onClicked: backend.command("next") }
                IconButton {implicitWidth:window.mobile ? 28 : 24;implicitHeight:window.mobile ? 32 : 24;padding:0;iconSize:19;glyph:window.vm.repeat==="one" ? "repeat-one" : "repeat";enabled:!window.multiGuest && !!window.current.title;selectedBackground:false;text: Theme.t("Повтор: ") + (window.vm.repeat || "off"); selected: window.vm.repeat !== "off"; onClicked: backend.command("repeat") }
            }
            RowLayout { Layout.fillWidth: true; spacing:window.mobile ? 7 : 11
                T {Layout.minimumWidth:25;text:window.time(window.vm.position);font.pixelSize:window.compact ? 9 : window.mobile ? 10 : 8;color:Theme.muted}
                MusicSlider { objectName: "seekSlider";Accessible.name:Theme.t("Позиция трека"); Layout.fillWidth: true; from: 0; to: Math.max(1,window.vm.duration || 0); modelValue: window.vm.position || 0; enabled: !window.multiGuest && (window.vm.duration || 0) > 0; editScope:String(window.vm.playbackGeneration || "0");onCommitted:(newValue,scope)=>backend.command("seek",{value:newValue,generation:scope}) }
                T {Layout.minimumWidth:25;text:window.time(window.vm.duration);horizontalAlignment:Text.AlignRight;font.pixelSize:window.compact ? 9 : window.mobile ? 10 : 8;color:Theme.muted}
            }
        }
        RowLayout {
            id:playerOptions
            objectName:"playerOptions"
            x:parent.width-width-player.edgePadding;y:window.mobile ? 20 : (parent.height-height)/2;spacing:window.compact ? 2 : window.small ? 5 : window.width<=1150 ? 9 : 14
            IconButton {id:expandButton;objectName:"expandPlayerButton";implicitWidth:window.compact ? 27 : 32;Layout.rightMargin:window.small ? 0 : 5;padding:window.compact ? 0 : 6;glyph:"expand";text:Theme.t("Открыть плеер");enabled:!!window.current.title;onClicked:window.openExpanded(expandButton)}
            IconButton {implicitWidth:window.compact ? 27 : 32;Layout.rightMargin:window.small ? 0 : 5;padding:window.compact ? 0 : 6;glyph:"queue";text:Theme.t("Очередь");selected:window.queueOpen;onClicked:window.queueOpen=!window.queueOpen}
            IconButton {implicitWidth:window.compact ? 27 : 32;Layout.rightMargin:window.small ? 0 : 5;padding:window.compact ? 0 : 6;glyph:window.vm.volume>0 ? "volume" : "volume-muted";text:window.vm.volume>0 ? Theme.t("Выключить звук") : Theme.t("Включить звук");onClicked:backend.command("volume",{value:window.vm.volume>0 ? 0 : window.lastAudibleVolume})}
            VolumeSlider {
                Layout.preferredWidth: window.compact ? 47 : window.mobile ? 64 : 86
                modelValue: window.vm.volume === undefined ? 70 : window.vm.volume
                rightSpace: player.edgePadding + window.shellInset
            }
        }
    }
    }
    }
    Rectangle {
        id: notice
        property string message: Theme.t(window.vm.notice) || Theme.t(window.vm.playerStatus) || ""
        anchors.horizontalCenter:parent.horizontalCenter;anchors.bottom:parent.bottom;anchors.bottomMargin:player.height+window.shellInset+(window.mobile ? 12 : 22)
        width:window.mobile ? Math.min(550,window.width-28) : Math.min(650,window.width-48,noticeMeasure.implicitWidth+76);height:Math.max(26,noticeText.implicitHeight)+26
        radius:12;color:"#292230";border.width:1;border.color:"#17ffffff"
        layer.enabled:visible
        layer.effect:MultiEffect {shadowEnabled:true;shadowColor:"black";shadowOpacity:.4;shadowBlur:1;blurMax:30;shadowVerticalOffset:8}
        visible:message.length>0;z:4
        onMessageChanged:if(message.length)dismissNotice.restart()
        T {id:noticeMeasure;text:notice.message;font.pixelSize:11;visible:false}
        RowLayout {anchors.fill:parent;anchors.leftMargin:21;anchors.rightMargin:13;anchors.topMargin:13;anchors.bottomMargin:13;spacing:16
            T {id:noticeText;Layout.fillWidth:true;text:notice.message;wrapMode:Text.WordWrap;elide:Text.ElideNone;font.pixelSize:11;cssLineHeight:1.6;color:"#e0d0ec"}
            IconButton {implicitWidth:26;implicitHeight:26;padding:4;glyph:"close";text:Theme.t("Закрыть уведомление");onClicked:backend.command("dismiss-notice")}
        }
        Timer { id:dismissNotice; interval:6500; onTriggered:backend.command("dismiss-notice") }
    }
    ExpandedPlayer {id:expandedView;anchors.fill:parent;property real reveal:window.expanded ? 1 : 0
        Behavior on reveal {id:expandedBehavior;enabled:Theme.motion;NumberAnimation {id:expandedReveal;duration:Theme.enterDuration;onDurationChanged:if(duration===0 && running)complete();easing.type:Easing.OutCubic}}
        visible:window.expanded || reveal>0;enabled:window.expanded;opacity:reveal
        transform:Translate {y:Theme.motion ? (1-expandedView.reveal)*12 : 0}
        app:window;z:3}
    }
    WindowResizeEdges {anchors.fill:parent;window:window;z:20;enabled:!window.modalOpen}
    function showMulti(){multiDialog.open()}
    function showUpdates(){updateDialog.open()}
    function openEqualizer(){if(vm.eqProfiles)equalizer.open()}
    component DialogHost: Loader {
        id:dialogHost
        active:false
        readonly property bool showing:!!item && item.visible
        function ensure(){active=true;return item}
        function open(){ensure().open()}
        // Keep rapid reopenings cheap. Release the controls after the exit
        // animation and any pending edits have finished.
        Timer {
            interval:5000
            running:dialogHost.active && !!dialogHost.item && !dialogHost.showing
            onTriggered:if(!dialogHost.showing)dialogHost.active=false
        }
        function close(){if(item)item.close()}
    }
    DialogHost {id:multiDialog;sourceComponent:MultiListeningDialog {parent:window.contentItem}}
    DialogHost {id:updateDialog;sourceComponent:UpdateDialog {parent:window.contentItem}}
    DialogHost {id:equalizer;sourceComponent:EqualizerDialog {parent:window.contentItem}}
    DialogHost {id:statsDialog;sourceComponent:StatisticsDialog {parent:window.contentItem}}
    DialogHost {id:shareDialog;sourceComponent:ShareDialog {parent:window.contentItem;app:window}}
    DialogHost {id:playlistDialog;sourceComponent:PlaylistDialog {parent:window.contentItem;app:window}}
    DialogHost {id:contentsDialog;sourceComponent:PlaylistContentsDialog {parent:window.contentItem;app:window}}
    DialogHost {id:sleepDialog;sourceComponent:SleepTimerDialog {parent:window.contentItem;app:window}}
    NativeDialogs.FolderDialog {id:folderDialog;title:Theme.t("Выбери папку с музыкой");onAccepted:backend.command("add-folder",{url:selectedFolder.toString()})}
}

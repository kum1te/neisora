import Neisora 1.0
import QtQuick
import QtQuick.Controls
import QtQuick.Controls.impl
import QtQuick.Layouts

Flickable {
    id:feed
    objectName:"feedView"
    required property var app
    function currentPlaylist(item) {
        return !!item.playlist && item.playlist===app.vm.playingPlaylist && !!app.vm.active
    }
    function playCard(item) {
        if(currentPlaylist(item)) backend.command("toggle")
        else backend.command("play",{key:item.key})
    }
    property var shelfOffsets:({})
    readonly property bool hasFeed:!app.loading && !app.vm.feedError && app.sections.length>0
    readonly property bool collectionActions:!app.loading && app.page==="collection" && !!app.vm.collection?.browseId && !!app.vm.authenticated
    readonly property bool heroVisible:!app.loading && !app.vm.feedError && app.sections.length>0 && (app.page==="home" || app.page==="mixes") && !!app.featured.title
    readonly property int headerTailGap:heroVisible ? (app.frosted ? 28 : 36) : app.page==="library" ? 28 : collectionActions ? 24 : app.frosted ? 25 : 28
    contentWidth:width;contentHeight:flow.implicitHeight
    clip:true;boundsBehavior:Flickable.StopAtBounds
    onMovementStarted:app.dismissContextMenus()
    onMovementEnded:{
        if ((app.page==="home" || app.page==="overview") && moreFeed.visible && !moreFeed.busy && contentY+height>=contentHeight-320)
            backend.command("more-feed")
    }
    onContentYChanged:app.dismissContextMenus()
    property var positions:({})
    property string navigationKey:""
    property string navigationRequest:""
    property bool usesFeed:false
    property var restorePosition:null
    Connections {target:backend;function onStateChanged(){
        const state=backend.state,request=state.navigationRequest || ""
        if(!request || request===feed.navigationRequest)return
        if(feed.navigationKey && feed.usesFeed){let saved=Object.assign({},feed.positions);saved[feed.navigationKey]={y:feed.contentY,shelves:Object.assign({},feed.shelfOffsets)};let keys=Object.keys(saved);if(keys.length>40)delete saved[keys[0]];feed.positions=saved}
        feed.navigationRequest=request;feed.navigationKey=state.navigationKey || "";feed.usesFeed=!!state.navigationUsesFeed
        feed.restorePosition=state.navigationRestore ? feed.positions[feed.navigationKey] || null : null
    }}
    function reset(){
        contentY=0
        shelfOffsets=restorePosition && !app.loading ? Object.assign({},restorePosition.shelves) : {}
        if(restorePosition && !app.loading){
            Qt.callLater(function(){feed.contentY=Math.max(0,Math.min(feed.restorePosition ? feed.restorePosition.y : 0,feed.contentHeight-feed.height))})
        }
    }
    // Store card offsets rather than pixels so resizing and opening the queue
    // keep the same leading card, including a partially dragged shelf.
    function saveOffset(index,value){shelfOffsets[index]=value}
    function revealControl(control) {
        const top=control.mapToItem(feed.contentItem,0,0).y-6
        const bottom=top+control.height+12
        if(top<contentY)contentY=Math.max(0,top)
        else if(bottom>contentY+height)contentY=Math.min(Math.max(0,contentHeight-height),bottom-height)
    }
    Component {
        id:categories
        Column {
            id:categoryShelf
            readonly property var dataRow:parent.sectionData
            spacing:12
            SectionHeading {width:parent.width;mobile:app.mobile;visible:!!categoryShelf.dataRow.title;section:categoryShelf.dataRow;number:categoryShelf.parent.index}
            Flow {
                width:parent.width
                spacing:9
                Repeater {
                    model:categoryShelf.dataRow.items
                    UiButton {
                        required property var modelData
                        objectName:"category-"+modelData.key
                        width:Math.min(implicitWidth,parent.width)
                        text:modelData.title
                        font.pixelSize:13
                        palette.buttonText:Theme.text
                        onVisualFocusChanged:if(visualFocus)feed.revealControl(this)
                        onClicked:app.perform(modelData)
                    }
                }
            }
        }
    }
    component ShelfArrow: IconButton {
        id:arrow
        implicitWidth:32;implicitHeight:30;iconSize:21;focusOutlineOffset:0
        Layout.alignment:Qt.AlignBottom
        Layout.bottomMargin:-3
        icon.color:enabled && (hovered || visualFocus) ? Theme.accent : Theme.text
        hoverBackground:false
        background:Item {}
        scale:down ? .86 : hovered && enabled ? 1.12 : 1
        Behavior on scale {enabled:!Theme.reducedMotion;NumberAnimation {duration:105}}
    }
    Column {
        id:flow;width:feed.width;spacing:0
        Loader {width:feed.width;sourceComponent:pageHeader;height:item ? item.implicitHeight+feed.headerTailGap : 0}
            LoadingSkeleton {width:parent.width;visible:app.loading}
            Item {
                visible:!app.loading && (!!app.vm.feedError || app.sections.length===0);width:parent.width;height:Math.max(app.compact ? 260 : 450,emptyCopy.implicitHeight)
                Column {
                    id:emptyCopy;anchors.centerIn:parent;width:parent.width;spacing:20
                    IconLabel {anchors.horizontalCenter:parent.horizontalCenter;width:38;height:38;icon.source:"qrc:/icons/"+(app.vm.feedError ? "music" : "search")+".svg";icon.width:38;icon.height:38;icon.color:"#8b719f"}
                    T {width:parent.width;text:app.vm.feedError ? Theme.t("Музыка пока не загрузилась") : app.page==="search" ? Theme.t("Ничего не нашлось") : Theme.t("Здесь пока пусто");font.pixelSize:23;font.weight:Font.Medium;horizontalAlignment:Text.AlignHCenter;wrapMode:Text.WordWrap;elide:Text.ElideNone}
                    T {anchors.horizontalCenter:parent.horizontalCenter;width:Math.min(500,parent.width);text:app.vm.feedError ? app.status : app.page==="search" ? Theme.t("Попробуй другое название или имя исполнителя.") : Theme.t("Подключи аккаунт, чтобы увидеть свою музыку и персональные миксы.");font.pixelSize:12;cssLineHeight:1.9;color:Theme.muted;horizontalAlignment:Text.AlignHCenter;wrapMode:Text.WordWrap;elide:Text.ElideNone}
                    UiButton {anchors.horizontalCenter:parent.horizontalCenter;visible:!!app.vm.feedError || !app.vm.authenticated;text:app.vm.feedError ? Theme.t("Попробовать снова") : Theme.t("Подключить YouTube");primary:true;icon.source:app.vm.feedError ? "qrc:/icons/refresh.svg" : "";onClicked:backend.command(app.vm.feedError ? "refresh" : "settings")}
                }
            }
        Repeater {
            model:backend.feed
            delegate:Loader {
                id:sectionLoader
                required property int index
                required property var track
                property var sectionData:track.data || ({items:[]})
                property bool inViewport:visible && feed.visible && y+height>feed.contentY-300 && y<feed.contentY+feed.height+300
                visible:feed.hasFeed
                width:feed.width;height:visible && item ? item.implicitHeight+34 : 0
                sourceComponent:sectionData.items.length && sectionData.items.every(i=>i.kind==="navigation") ? categories : sectionData.again ? againSection : sectionData.cards && app.page!=="search" ? feedSection : songSection
            }
        }
        Item {width:feed.width;height:moreFeed.visible ? moreFeed.height+25 : 0
            UiBusyButton {id:moreFeed;objectName:"moreFeedButton";anchors.horizontalCenter:parent.horizontalCenter;visible:!app.loading && !app.vm.feedError && !!app.vm.hasMore;busy:!!app.vm.moreLoading;implicitHeight:busy ? 40 : 37;enabled:!busy;text:Theme.t("Ещё музыка");onClicked:backend.command("more-feed")}
        }
        Rectangle {width:feed.width;height:1;color:Theme.line;visible:feed.hasFeed}
        Item {width:feed.width;height:62;visible:feed.hasFeed
            T {y:24;text:"neisora.";font.pixelSize:12;font.weight:Theme.cssWeight(650);font.letterSpacing:-.4;color:Theme.muted}
            T {y:26;anchors.right:parent.right;text:Theme.t("Музыка и подборки — YouTube Music");font.pixelSize:8;color:"#44454e"}
        }
    }
    ScrollBar.vertical:UiScrollBar {parent:feed.parent;x:feed.x+feed.width+app.scrollbarOffset;y:feed.y;height:feed.height;width:6;visible:feed.visible && !app.queueOverlay && size<1}
        Component { id: pageHeader; Column {
            width:feed.width;spacing:(app.frosted ? 25 : 28)-(app.page==="library" ? 8 : 0); topPadding:app.contentTop
            Item {
                id:pageHeading;width:parent.width
                readonly property int gap:app.mobile ? 12 : 14
                readonly property bool wrapRight:app.mobile && Math.max(titleMetrics.advanceWidth(app.heading),eyebrow.implicitWidth)+rightBox.width+gap>width
                height:wrapRight ? headingCopy.implicitHeight+gap+rightBox.height : Math.max(headingCopy.implicitHeight,rightBox.height)
                FontMetrics {id:titleMetrics;font:headingTitle.font}
                Column {
                    id:headingCopy;width:pageHeading.wrapRight ? parent.width : Math.max(0,parent.width-rightBox.width-pageHeading.gap);spacing:10
                    T {id:eyebrow;text:app.page==="search" ? Theme.t("НАЙДИ СВОЁ ЗВУЧАНИЕ") : Theme.t("МУЗЫКА, КОТОРАЯ РЯДОМ");font.pixelSize:9;font.letterSpacing:2.1;font.weight:Font.DemiBold;color:Theme.eyebrowColor}
                    T {id:headingTitle;width:parent.width;text:app.heading;cssLineHeight:1.2;height:Math.max(1,lineCount)*font.pixelSize*1.2;font.pixelSize:app.mobile ? 29 : 32;font.weight:Theme.cssWeight(630);font.letterSpacing:-1.2;wrapMode:app.mobile ? Text.Wrap : Text.WordWrap;elide:Text.ElideNone}
                }
                Item {
                    id:rightBox
                    x:pageHeading.wrapRight ? 0 : parent.width-width
                    y:pageHeading.wrapRight ? headingCopy.implicitHeight+pageHeading.gap : app.mobile ? 2 : (parent.height-height)/2
                    width:app.vm.authenticated ? sourceBadge.implicitWidth : connectButton.implicitWidth
                    height:app.vm.authenticated ? sourceBadge.implicitHeight : connectButton.implicitHeight
                    UiButton {id:connectButton;objectName:"connectYouTubeButton";text:Theme.t("Подключить YouTube");visible:!app.vm.authenticated;font.pixelSize:10;implicitHeight:38;leftPadding:14;rightPadding:14;palette.buttonText:"#baadce";icon.source:"qrc:/icons/log-in.svg";icon.width:16;icon.height:16;onClicked:backend.command("settings")
                        background:Rectangle {radius:20;color:connectButton.hovered ? "#0fcbb0ff" : "#03ffffff";border.width:1;border.color:"#11ffffff"}
                    }
                    Row {id:sourceBadge;visible:!!app.vm.authenticated;spacing:7
                        Rectangle {y:(parent.height-height)/2;width:5;height:5;radius:3;color:"#b9a2d9"}
                        T {text:"YouTube Music";font.pixelSize:app.mobile ? 9 : 10;color:app.frosted ? Theme.muted : "#787885"}
                    }
                }
            }
            Item {
                width:parent.width;visible:app.page==="library"
                height:Math.max(libraryFlow.implicitHeight,newPlaylist.visible ? newPlaylist.y+newPlaylist.height : 0)
                Flow {id:libraryFlow;width:parent.width;spacing:8
                    Repeater {model:[{id:"playlists",label:Theme.t("Плейлисты")},{id:"albums",label:Theme.t("Альбомы")},{id:"songs",label:Theme.t("Треки")}]
                        LibraryTab {required property var modelData;text:modelData.label;selected:app.vm.libraryCategory===modelData.id;onClicked:backend.command("library",{category:modelData.id})}
                    }
                    LibraryTab {id:deviceTab;text:Theme.t("На устройстве");onClicked:backend.command("local")}
                }
                LibraryTab {
                    id:newPlaylist;text:Theme.t("Создать плейлист");glyph:"plus";visible:app.vm.libraryCategory==="playlists" && !!app.vm.authenticated
                    x:Math.max(0,parent.width-width)
                    y:x>=deviceTab.x+deviceTab.width+8 ? deviceTab.y : deviceTab.y+deviceTab.height+8
                    onClicked:app.showPlaylist("create","")
                }
            }
            Flow {
                objectName:"searchFilters"
                width:parent.width;spacing:8;visible:app.page==="search"
                Repeater {
                    model:[{id:"all",label:Theme.t("Все")},{id:"songs",label:Theme.t("Треки")},{id:"albums",label:Theme.t("Альбомы")},{id:"artists",label:Theme.t("Артисты")},{id:"playlists",label:Theme.t("Плейлисты")}]
                    UiButton {required property var modelData;objectName:"searchFilter-"+modelData.id;text:modelData.label;primary:(app.vm.searchFilter || "all")===modelData.id;implicitHeight:34;onClicked:backend.command("search",{query:app.vm.searchQuery,filter:modelData.id})}
                }
            }
            Flow {
                width:parent.width;spacing:10
                visible:feed.collectionActions
                UiBusyButton {objectName:"saveCollectionButton";implicitHeight:40;busy:!!app.vm.collectionBusy;text:app.vm.collection?.saved ? Theme.t("В медиатеке") : Theme.t("Сохранить в медиатеку");icon.source:"qrc:/icons/"+(app.vm.collection?.saved ? "bookmark-check" : "bookmark")+".svg";enabled:!busy;onClicked:backend.command("save-collection",{saved:!app.vm.collection.saved,generation:app.vm.pageGeneration})}
                UiButton { text:Theme.t("Добавить треки");icon.source:"qrc:/icons/plus.svg"; visible:!!app.vm.collection && !!app.vm.collection.editable; onClicked:backend.command("playlist-tracks") }
                UiButton { text:Theme.t("Изменить");icon.source:"qrc:/icons/pencil.svg"; visible:!!app.vm.collection && !!app.vm.collection.editable; onClicked:app.showPlaylist("edit","") }
                IconButton { glyph:"trash";iconSize:17;text:Theme.t("Удалить плейлист"); visible:!!app.vm.collection && !!app.vm.collection.editable; onClicked:app.showPlaylist("delete","") }
            }
            Rectangle {
                width: parent.width; height:Math.max(app.frosted ? (app.mobile ? 220 : 240) : app.compact ? 210 : app.mobile ? 220 : app.width>=1600 ? 320 : app.width<=1150 ? 245 : 280,heroCopy.implicitHeight+(app.frosted ? (app.compact ? 40 : app.mobile ? 46 : 66) : app.compact ? 38 : app.mobile ? 46 : app.width<=1150 ? 58 : 68))
                visible:feed.heroVisible
                radius:app.frosted ? (app.mobile ? 15 : 19) : 17;border.width:1;border.color:app.frosted ? Theme.glassEdge : Qt.alpha(Theme.accent,.075)
                color:"transparent"
                HeroBackdrop {anchors.fill:parent;anchors.margins:1;radius:parent.radius-1;glass:app.frosted}
                Cover {color:"transparent";showPlaceholder:false;imagePosition:Qt.vector2d(.5,.4);anchors.fill:parent;radius:app.frosted ? (app.mobile ? 15 : 19) : 18;opacity:app.frosted ? .12 : .055;imageKey:app.featured.image || "";pixelSize:384;visible:artworkUrl.length>0}
                Cover {id:heroArt;color:Theme.surface;placeholderGlyph:"mixes";placeholderSize:70;placeholderColor:Theme.text;shadowEnabled:true;shadowStrength:.333;shadowDistance:20;shadowRadius:36; anchors.right: parent.right; anchors.rightMargin:app.frosted ? 33 : app.width<=1150 ? 28 : 42; anchors.verticalCenter: parent.verticalCenter; width:app.frosted ? 172 : app.width>=1600 ? 225 : app.width<=1150 ? 155 : 194; height: width; visible:!app.hideHeroArt; imageKey: app.featured.image || ""; pixelSize: 256; rotation: 5;radius:13
                    TapHandler {enabled:!!app.featured.key;onTapped:backend.command("browse",{key:app.featured.key})}
                    HoverHandler {cursorShape:Qt.PointingHandCursor}
                }
                Rectangle {
                    // CSS positions the badge inside the rotated artwork, then
                    // counter-rotates its contents. Keep that transformed centre.
                    readonly property real artAngle:heroArt.rotation*Math.PI/180
                    readonly property real centreOffset:heroArt.height/2+12-height/2
                    x:heroArt.x+(heroArt.width-width)/2-Math.sin(artAngle)*centreOffset
                    y:heroArt.y+heroArt.height/2+Math.cos(artAngle)*centreOffset-height/2;visible:heroArt.visible
                    width:badgeContent.implicitWidth+26;height:31;radius:16;color:app.frosted ? Theme.surface : "#27212f";border.width:1;border.color:app.frosted ? Theme.glassEdge : Qt.alpha(Theme.text,.1)
                    Row {id:badgeContent;anchors.centerIn:parent;spacing:7
                        IconLabel {width:12;height:12;icon.source:"qrc:/icons/headphones.svg";icon.width:12;icon.height:12;icon.color:Theme.accent}
                        T {text:Theme.t("Только музыка");font.pixelSize:9;color:Theme.accent}
                    }
                }
                Column {
                    id:heroCopy
                    x:app.frosted ? (app.compact ? 20 : app.mobile ? 23 : 33) : app.compact ? 19 : app.mobile ? 23 : app.width<=1150 ? 29 : 43
                    anchors.verticalCenter:parent.verticalCenter
                    width:parent.width-(app.hideHeroArt ? x*2 : app.small ? 250 : 330)
                    spacing:0
                    Row {height:app.frosted ? 16 : 15;spacing:7
                        T {text:"✦";font.pixelSize:13;color:"#e1c4ff";anchors.verticalCenter:parent.verticalCenter}
                        T {text:app.vm.authenticated ? Theme.t("ПОДОБРАНО ДЛЯ ТЕБЯ") : Theme.t("ОТКРОЙ СВОЮ МУЗЫКУ");font.pixelSize:app.frosted ? 9 : 8;font.weight:Font.DemiBold;font.letterSpacing:2;color:Theme.accent;anchors.verticalCenter:parent.verticalCenter}
                    }
                    Item {width:1;height:17}
                    T {
                        width:Math.min(parent.width,620)
                        text:app.featured.title || ""
                        font.pixelSize:app.frosted ? (app.compact ? 27 : app.mobile ? 30 : Math.min(46,Math.max(28,app.width*.031))) : app.compact ? 26 : app.mobile ? 29 : app.width<=1150 ? 34 : Math.min(46,Math.max(27,app.width*.034))
                        font.weight:Font.DemiBold;font.letterSpacing:-1.5
                        height:implicitHeight
                        verticalAlignment:Text.AlignVCenter;lineHeightMode:Text.FixedHeight;lineHeight:font.pixelSize*1.1
                        maximumLineCount:2;wrapMode:Text.WordWrap
                    }
                    Item {width:1;height:app.small ? 8 : 14}
                    T {width:parent.width;text:app.featured.subtitle || Theme.t("Включай и оставайся в своём ритме.");font.pixelSize:12;color:app.frosted ? Theme.mix(Theme.text,Theme.surface,.76) : Theme.muted;height:implicitHeight;verticalAlignment:Text.AlignVCenter;lineHeightMode:Text.FixedHeight;lineHeight:21.6;maximumLineCount:2;wrapMode:Text.WordWrap}
                    Item {width:1;height:24}
                    Flow {width:parent.width;spacing:10
                        UiButton {readonly property bool playing:feed.currentPlaylist(app.featured) && !app.vm.paused;text:playing ? Theme.t("Пауза") : Theme.t("Слушать");primary:true;enabled:!app.vm.resolving && !app.vm.queueLoading;icon.source:playing ? "qrc:/icons/pause-filled.svg" : "qrc:/icons/play-filled.svg";icon.width:17;icon.height:17;implicitHeight:app.frosted ? 43 : 41;onClicked:feed.playCard(app.featured)}
                        UiButton {text:Theme.t("Открыть подборку");iconOnRight:true;icon.source:"qrc:/icons/arrow-up-right.svg";icon.width:15;icon.height:15;implicitHeight:39;onClicked:backend.command("browse",{key:app.featured.key})}
                    }
                }
            }

        }
        }
        Component { id: feedSection; Column {
            id: shelf
            property var modelData: parent && parent.sectionData && parent.sectionData.items ? parent.sectionData : ({items:[],cards:false,title:"",subtitle:""})
            property bool inViewport:!!parent.inViewport
            property int sectionIndex:parent.index
            width:feed.width;spacing:cards.overflows ? 13 : 18
            RowLayout {
                width:parent.width;spacing:1
                SectionHeading {
                    id:shelfHeading;showNumber:!cards.overflows
                    Layout.fillWidth:true;Layout.minimumWidth:0;clip:true
                    fallbackTitle:app.page==="search" ? Theme.t("Результаты") : Theme.t("Треки")
                    mobile:app.mobile;section:shelf.modelData;number:shelf.sectionIndex
                }
                ShelfArrow {
                    id:previousPage;objectName:"shelfPrevious-"+shelf.sectionIndex
                    visible:cards.overflows;enabled:cards.destination>.5
                    glyph:"chevron-left";text:Theme.t("Листать назад")
                    Accessible.name:text+" — "+(shelf.modelData.title || shelfHeading.fallbackTitle)
                    onVisualFocusChanged:if(visualFocus)feed.revealControl(previousPage)
                    onClicked:cards.turn(-1)
                }
                ShelfArrow {
                    id:nextPage;objectName:"shelfNext-"+shelf.sectionIndex
                    Layout.rightMargin:-5
                    visible:cards.overflows;enabled:cards.destination<cards.limit-.5
                    glyph:"chevron-right";text:Theme.t("Листать вперёд")
                    Accessible.name:text+" — "+(shelf.modelData.title || shelfHeading.fallbackTitle)
                    onVisualFocusChanged:if(visualFocus)feed.revealControl(nextPage)
                    onClicked:cards.turn(1)
                }
            }
            ListView {
                id: cards
                objectName:"shelfCards-"+shelf.sectionIndex
                readonly property bool hasSongCards:shelf.modelData.items.some(item=>item.kind==="song")
                // Calculate the extent from the full shelf even while its offscreen
                // delegates are unloaded. Showing the arrows must not reflow the feed.
                // Integer widths keep ListView originX stable when delegates are recycled.
                readonly property int tileWidth:Math.max(1,Math.floor(app.cardWidth(width)))
                readonly property int pitch:tileWidth+spacing
                readonly property real limit:Math.max(0,shelf.modelData.items.length*pitch-spacing-width)
                readonly property bool overflows:limit>.5
                readonly property real offset:contentX-originX
                readonly property real destination:slide.running ? slide.to-originX : offset
                width: parent.width; height: app.cardWidth(width)+72.4+(hasSongCards ? 32 : 0); visible: shelf.modelData.cards
                orientation: ListView.Horizontal; spacing: app.cardGap; clip: true; reuseItems: true
                boundsBehavior:Flickable.StopAtBounds
                model:shelf.inViewport ? shelf.modelData.items : []
                function restoreOffset() {
                    if(!count || !width || moving || slide.running)return
                    forceLayout()
                    contentX=originX+Math.min(limit,(feed.shelfOffsets[shelf.sectionIndex] || 0)*pitch)
                }
                function turn(direction) {
                    if(!count || dragging)return
                    const step=Math.max(1,Math.floor((width+spacing+.5)/pitch))*pitch
                    const start=destination
                    const keyboard=direction>0 ? nextPage.visualFocus : previousPage.visualFocus
                    const page=direction>0 ? Math.floor((start+.5)/step)+1 : Math.ceil((start-.5)/step)-1
                    const target=Math.max(0,Math.min(limit,page*step))
                    cancelFlick()
                    slide.stop()
                    feed.saveOffset(shelf.sectionIndex,target/pitch)
                    if(Theme.reducedMotion)contentX=originX+target
                    else {
                        slide.to=originX+target
                        slide.start()
                    }
                    // Keep keyboard focus usable when this button reaches its edge.
                    if(keyboard && target>=limit-.5)previousPage.forceActiveFocus(Qt.BacktabFocusReason)
                    else if(keyboard && target<=.5)nextPage.forceActiveFocus(Qt.TabFocusReason)
                }
                NumberAnimation {
                    id:slide;target:cards;property:"contentX"
                    duration:245;easing.type:Easing.OutCubic
                }
                // Qt 6.10 can emit contentXChanged while replacing the delegate
                // model. Reading ListView.model then can dereference a null model.
                onModelChanged:{slide.stop();if(shelf.inViewport)Qt.callLater(restoreOffset)}
                onLimitChanged:{slide.stop();if(count)Qt.callLater(restoreOffset)}
                Connections {
                    target:feed
                    function onShelfOffsetsChanged(){if(cards.count)Qt.callLater(cards.restoreOffset)}
                }
                onMovementStarted:{slide.stop();app.dismissContextMenus()}
                onContentXChanged:{
                    app.dismissContextMenus()
                    if(moving && shelf.inViewport && count)feed.saveOffset(shelf.sectionIndex,Math.max(0,Math.min(limit,offset))/pitch)
                }
                delegate: ItemDelegate {
                    id: card
                    required property var modelData
                    readonly property bool focusedWithin:{for(let item=app.activeFocusItem;item;item=item.parent)if(item===card)return true;return false}
                    onFocusedWithinChanged:{
                        if(!focusedWithin || !app.activeFocusItem || !app.activeFocusItem.visualFocus)return
                        feed.revealControl(app.activeFocusItem)
                        if(x>=cards.contentX-.5 && x+width<=cards.contentX+cards.width+.5)return
                        slide.stop()
                        cards.cancelFlick()
                        cards.contentX=x<cards.contentX ? x : x+width-cards.width
                        feed.saveOffset(shelf.sectionIndex,Math.max(0,cards.offset)/cards.pitch)
                    }
                    width:cards.tileWidth;height:cards.height-18; padding: 0; hoverEnabled: true
                    background: Rectangle { color: "transparent" }
                    contentItem: Column {spacing:0
                        Cover { objectName:"cardArt-"+card.modelData.key;placeholderSize:35;placeholderColor:"#82718f";placeholderGradient:true;width: card.width; height: width; imageKey: card.modelData.image || ""; pixelSize:256;outlineWidth:app.frosted ? 1 : 0;outlineColor:Theme.line;radius:card.modelData.kind==="artist" ? width/2 : app.frosted ? 15 : 11
                            imageZoom:card.hovered ? 1.035 : 1
                            Behavior on imageZoom {enabled:Theme.motion;NumberAnimation {duration:250;easing.type:Easing.BezierSpline;easing.bezierCurve:[.25,.1,.25,1,1,1]}}
                            IconButton {
                                id:cardPlay
                                objectName:"cardPlay-"+card.modelData.key
                                readonly property bool playing:feed.currentPlaylist(card.modelData) && !app.vm.paused
                                enabled:!app.vm.resolving && !app.vm.queueLoading
                                readonly property bool revealed:playing || app.frosted || card.hovered || card.focusedWithin
                                anchors.bottom:parent.bottom;anchors.right:parent.right;anchors.margins:9
                                prominent:true;glyph:playing ? "pause-filled" : "play-filled";text:playing ? Theme.t("Пауза") : Theme.t("Слушать");implicitWidth:app.frosted ? 34 : 38
                                visible:card.modelData.kind!=="artist";opacity:revealed ? 1 : 0
                                Behavior on opacity {enabled:Theme.motion;NumberAnimation {duration:150}}
                                transform:Translate {y:cardPlay.revealed ? 0 : 4;Behavior on y {enabled:Theme.motion;NumberAnimation {duration:150}}}
                                busy:app.vm.pendingKey===card.modelData.key && !!app.vm.queueLoading
                                onClicked:feed.playCard(card.modelData)
                            }
                        }
                        Item {width:1;height:12}
                        Button {
                            id:cardTitle;objectName:"cardTitle-"+card.modelData.key
                            width:parent.width;height:20.8;padding:0;hoverEnabled:true
                            Accessible.name:card.modelData.title || Theme.t("Подборка")
                            contentItem:T {verticalAlignment:Text.AlignVCenter;text:card.modelData.title || "";font.pixelSize:13;font.weight:Theme.cssWeight(550);color:cardTitle.hovered ? Theme.accent : Theme.text}
                            background:Item {}
                            Rectangle {anchors.fill:parent;anchors.margins:-6;color:"transparent";border.width:2;border.color:Theme.accent;visible:cardTitle.visualFocus}
                            onClicked:app.openDetails(card.modelData)
                        }
                        Item {width:1;height:4}
                        ArtistCredit {width:parent.width;height:17.6;app:feed.app;entry:card.modelData;pixelSize:11}
                        Row {
                            visible:card.modelData.kind==="song";width:parent.width;height:visible ? 32 : 0
                            topPadding:5;spacing:3;layoutDirection:Qt.RightToLeft
                            IconButton {objectName:"cardQueue-"+card.modelData.key;implicitWidth:28;implicitHeight:27;iconSize:16;glyph:"list-plus";text:Theme.t("Добавить в очередь: ")+(card.modelData.title || Theme.t("трек"));enabled:card.modelData.available!==false;onClicked:backend.command("enqueue",{key:card.modelData.key})}
                            IconButton {objectName:"cardNext-"+card.modelData.key;implicitWidth:28;implicitHeight:27;iconSize:16;glyph:"list-start";text:Theme.t("Воспроизвести следующим: ")+(card.modelData.title || Theme.t("трек"));enabled:card.modelData.available!==false;onClicked:backend.command("enqueue",{key:card.modelData.key,next:true})}
                        }
                    }
                    onClicked: app.perform(modelData)
                    Accessible.name: modelData.title || Theme.t("Подборка")
                }
            }
        }
        }

    component LibraryTab:Button {
        id:tab
        property bool selected:false
        property string glyph:""
        implicitHeight:contentItem.implicitHeight+22;leftPadding:20;rightPadding:20
        font.family:Theme.fontFamily;font.pixelSize:13
        contentItem:IconLabel {text:tab.text;font:tab.font;spacing:8;display:tab.glyph ? AbstractButton.TextBesideIcon : AbstractButton.TextOnly;icon.source:tab.glyph ? "qrc:/icons/"+tab.glyph+".svg" : "";icon.width:16;icon.height:16;icon.color:tab.selected || tab.hovered ? Theme.text : Theme.muted;color:tab.selected || tab.hovered ? Theme.text : Theme.muted}
        background:Rectangle {radius:height/2;color:tab.hovered ? Theme.surface : tab.selected ? Qt.alpha(Theme.accent,.12) : "transparent";border.width:1;border.color:tab.selected ? Theme.accent : Theme.line}
        Rectangle {anchors.fill:parent;anchors.margins:-6;radius:height/2;color:"transparent";border.width:2;border.color:Theme.accent;visible:tab.visualFocus}
    }
    Component {
        id: againSection
        Column {
            id: again
            objectName:"listenAgain"
            width:feed.width
            spacing:14
            readonly property var entries:parent.sectionData.items
            readonly property int pages:Math.ceil(entries.length/9)
            readonly property bool compactTiles:width<670
            property int page:0
            onPagesChanged:page=Math.max(0,Math.min(page,pages-1))
            RowLayout {
                width:parent.width
                SectionHeading {
                    Layout.fillWidth:true
                    section:again.parent.sectionData
                    mobile:app.mobile
                    showNumber:false
                }
                ShelfArrow {
                    objectName:"againPrevious"
                    visible:again.pages>1; enabled:again.page>0
                    glyph:"chevron-left";text:Theme.t("Листать назад")
                    onClicked:again.page--
                }
                ShelfArrow {
                    objectName:"againNext"
                    visible:again.pages>1; enabled:again.page+1<again.pages
                    glyph:"chevron-right";text:Theme.t("Листать вперёд")
                    onClicked:again.page++
                }
            }
            Item {
                id:slider
                width:parent.width;clip:true
                readonly property int gap:again.compactTiles ? 6 : 10
                readonly property int rows:Math.min(3,Math.ceil(again.entries.length/3))
                height:rows*(again.compactTiles ? Math.floor((width-2*gap)/3) : 72)+Math.max(0,rows-1)*gap
                Row {
                    property real displayedPage:again.page
                    x:-displayedPage*slider.width
                    Behavior on displayedPage {enabled:Theme.motion;NumberAnimation {duration:255;easing.type:Easing.OutCubic}}
                    Repeater {
                        model:again.pages
                        Grid {
                            id:tiles
                            required property int index
                            width:slider.width;columns:3
                            enabled:index===again.page
                            property bool requested:false
                            onEnabledChanged:if(enabled)requested=true
                            Component.onCompleted:if(enabled)requested=true
                            spacing:again.compactTiles ? 6 : 10
                            readonly property int tileWidth:Math.floor((width-2*spacing)/3)
                            Repeater {
                                model:again.entries.slice(tiles.index*9,tiles.index*9+9)
                                delegate: ItemDelegate {
                                    id:tile
                                    required property var modelData
                                    objectName:"again-"+modelData.key
                                    width:tiles.tileWidth
                                    height:again.compactTiles ? width : 72
                                    hoverEnabled:true
                                    padding:0
                                    Accessible.name:modelData.title
                                    onClicked:app.perform(modelData)
                                    onVisualFocusChanged:if(visualFocus)feed.revealControl(tile)
                                    background:Rectangle {
                                        Behavior on color {enabled:Theme.motion;ColorAnimation {duration:Theme.feedbackDuration;onDurationChanged:if(duration===0 && running)complete()}}
                                        color:tile.hovered ? Qt.alpha(Theme.accent,.14) : Theme.surface
                                        radius:10
                                        border.color:tile.visualFocus ? Theme.accent : Theme.line
                                        border.width:tile.visualFocus ? 2 : 1
                                    }
                                    contentItem:Item {
                                        Cover {
                                            id:againCover
                                            anchors.verticalCenter:parent.verticalCenter
                                            x:again.compactTiles ? 0 : 7
                                            width:again.compactTiles ? parent.width : 58;height:width
                                            imageKey:tiles.requested ? tile.modelData.image || "" : ""
                                            pixelSize:again.compactTiles ? 192 : 96
                                            placeholderGradient:true
                                            radius:again.compactTiles ? 10 : 6
                                            outlineColor:Theme.accent
                                            outlineWidth:tile.visualFocus ? 2 : 0
                                            Rectangle {
                                                visible:again.compactTiles;anchors.fill:parent;radius:parent.radius
                                                gradient:Gradient {
                                                    GradientStop { position:0.35;color:"transparent" }
                                                    GradientStop { position:1;color:"#ed08080d" }
                                                }
                                            }
                                        }
                                        Column {
                                            x:again.compactTiles ? 8 : 77
                                            y:again.compactTiles ? parent.height-height-8 : (parent.height-height)/2
                                            width:Math.max(1,parent.width-x-10)
                                            spacing:5
                                            TextLink {width:parent.width;text:tile.modelData.title || "";font.weight:Font.DemiBold;font.pixelSize:again.compactTiles ? 12 : 13;textColor:again.compactTiles ? "white" : Theme.text;onClicked:app.openDetails(tile.modelData)}
                                            ArtistCredit {width:parent.width;app:feed.app;entry:tile.modelData;visible:!again.compactTiles;pixelSize:11}
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            PageIndicator {
                anchors.horizontalCenter:parent.horizontalCenter
                visible:count>1;interactive:true
                count:again.pages
                currentIndex:again.page
                onCurrentIndexChanged:if(currentIndex>=0 && currentIndex<again.pages)again.page=currentIndex
                delegate:Rectangle {
                    required property int index
                    implicitWidth:7;implicitHeight:7;radius:4
                    color:index===again.page ? Theme.accent : Qt.alpha(Theme.text,.25)
                }
            }
        }
    }
    Component {id:songSection;Column {
        id:section
        property var sectionData:parent.sectionData || ({items:[]})
        property bool inViewport:!!parent.inViewport
        property real absoluteY:parent.y
        function canMove(index,up){
            const rows=sectionData.items
            if(index<0 || index>=rows.length)return false
            return up ? index>0 && !!rows[index-1].setVideoId : index+1<rows.length && (!app.vm.hasMore || index+2<rows.length && !!rows[index+2].setVideoId)
        }
        width:feed.width;spacing:18
        SectionHeading {fallbackTitle:app.page==="search" ? Theme.t("Результаты") : Theme.t("Треки");mobile:app.mobile;width:parent.width;section:section.sectionData;number:section.parent.index}
        Item {
            id:tracksRegion
            readonly property int rowCount:section.sectionData.items.length
            width:parent.width;height:rowCount*Theme.songRowHeight+Math.max(0,rowCount-1)*Theme.trackRowGap
            ListView {
                id:tracks
                property real offset:Math.max(0,Math.min(tracksRegion.height-height,feed.contentY-section.absoluteY-tracksRegion.y-200))
                y:offset;width:parent.width;height:Math.min(tracksRegion.height,feed.height+400)
                contentY:offset;clip:true;interactive:false;reuseItems:true;cacheBuffer:116;spacing:Theme.trackRowGap
                model:section.inViewport ? section.sectionData.items.length : 0
                delegate:TrackRow {
                    required property int index
                    width:tracks.width;height:Theme.songRowHeight
                    app:feed.app
                    entry:section.sectionData.items[index] || ({})
                    playlistCanMoveUp:section.canMove(index,true)
                    playlistCanMoveDown:section.canMove(index,false)
                }
            }
        }
    }}
}

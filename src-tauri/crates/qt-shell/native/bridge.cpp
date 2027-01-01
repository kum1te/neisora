#include <QGuiApplication>
#ifdef Q_OS_WIN
#include <qt_windows.h>
#endif
#include <QMediaDevices>
#include <QAudioDevice>
#include <QCryptographicHash>
#include <QStyleHints>
#include <QQmlApplicationEngine>
#include <QQmlContext>
#include <QQmlIncubationController>
#include <QQmlPropertyMap>
#include <QQuickStyle>
#include <QQuickWindow>
#include <QQuickItem>
#include <QQuickItemGrabResult>
#include <QMouseEvent>
#include <QEnterEvent>
#include <QAbstractListModel>
#include <QJsonDocument>
#include <QJsonObject>
#include <QJsonArray>
#include <QVariantMap>
#include <QTimer>
#include <QDir>
#include <QFileInfo>
#include <QImage>
#include <QIcon>
#include <QPixmap>
#include <QClipboard>
#include <QDesktopServices>
#include <QFontDatabase>
#include <QFont>
#include <QQuickTextDocument>
#include <QTextCursor>
#include <QTextBlock>
#include <QTextBlockFormat>
#include <cmath>
#include <mutex>
#include <clocale>
#include <functional>
#include <cstdlib>
#ifdef __GLIBC__
#include <malloc.h>
#endif

using Dispatch = void (*)(const char *, size_t);

static void captureWindow(QQuickWindow *window,const QString &path,std::function<void(bool)> completed = {});
static bool clickControl(QQuickWindow *window,const char *name,double fraction);
class TrackModel final : public QAbstractListModel {
    Q_OBJECT
    Q_PROPERTY(int count READ rowCount NOTIFY countChanged)
    Q_PROPERTY(int selectedIndex READ selectedIndex NOTIFY selectionChanged)
public:
    using QAbstractListModel::QAbstractListModel;
    int rowCount(const QModelIndex &parent = {}) const override { return parent.isValid() ? 0 : rows.size(); }
    QVariant data(const QModelIndex &index, int role) const override {
        return index.isValid() && index.row() < rows.size() && role == Qt::UserRole ? rows[index.row()] : QVariant{};
    }
    Q_INVOKABLE QVariantMap get(int row) const {return row>=0 && row<rows.size() ? rows[row].toMap() : QVariantMap{};}
    int selectedIndex() const {
        if (selection >= 0 && selection < rows.size() && rows.size() == allRows.size()
                && rows.at(selection).toMap().value("selected").toBool())
            return selection;
        for(int i=0;i<rows.size();++i) if(rows[i].toMap().value("selected").toBool()) return i;
        return -1;
    }
    QHash<int, QByteArray> roleNames() const override { return {{Qt::UserRole, "track"}}; }
    void replace(const QVariantList &value) { beginResetModel(); rows = value; endResetModel(); emit countChanged(); emit selectionChanged(); }
    void append(const QVariantList &value) {
        if (value.isEmpty()) return;
        const int start = rows.size(); beginInsertRows({}, start, start + value.size() - 1);
        rows.append(value); endInsertRows(); emit countChanged();
    }
    static QVariantList filtered(const QVariantList &source, const QString &query) {
        if (query.isEmpty()) return source;
        QVariantList result;
        for (const auto &row : source) {
            const auto map = row.toMap();
            if ((map.value("title").toString() + " " + map.value("subtitle").toString()).contains(query, Qt::CaseInsensitive))
                result.append(row);
        }
        return result;
    }
    void filter(const QString &query) { replace(filtered(allRows, query)); }
    void selectOccurrence(int previous, int current) {
        if (previous == current) return;
        selection = current;
        for (int position : {previous, current}) {
            if (position < 0 || position >= allRows.size()) continue;
            auto row = allRows.at(position).toMap();
            row["selected"] = position == current;
            allRows[position] = row;
            int visible = position;
            if (rows.size() != allRows.size()) {
                visible = 0;
                while (visible < rows.size() && rows.at(visible).toMap().value("index").toInt() != position)
                    ++visible;
            }
            if (visible < rows.size()) {
                rows[visible] = row;
                emit dataChanged(index(visible), index(visible), {Qt::UserRole});
            }
        }
        emit selectionChanged();
    }
    void setQueue(const QVariantList &value, const QString &query, int current) {
        selection = current;
        allRows=value;
        reconcile(filtered(value, query), "occurrence");
    }
    void reconcile(const QVariantList &visible, const QString &identityRole) {
        auto identity=[&identityRole](const QVariant &row){return row.toMap().value(identityRole).toString();};
        if (rows.isEmpty()) {
            append(visible);
            emit selectionChanged();
            return;
        }
        const auto oldCount=rows.size();
        int prefix=0,suffix=0;
        while(prefix<rows.size() && prefix<visible.size() && identity(rows.at(prefix))==identity(visible[prefix]))++prefix;
        while(suffix<rows.size()-prefix && suffix<visible.size()-prefix && identity(rows.at(rows.size()-1-suffix))==identity(visible[visible.size()-1-suffix]))++suffix;
        const int remove=rows.size()-prefix-suffix,insert=visible.size()-prefix-suffix;
        if(remove) {beginRemoveRows({},prefix,prefix+remove-1);rows.erase(rows.begin()+prefix,rows.begin()+prefix+remove);endRemoveRows();}
        if(insert) {beginInsertRows({},prefix,prefix+insert-1);for(int i=0;i<insert;++i)rows.insert(prefix+i,visible[prefix+i]);endInsertRows();}
        for(int i=0;i<visible.size();++i) if(rows.at(i)!=visible[i]) {rows[i]=visible[i];emit dataChanged(index(i),index(i),{Qt::UserRole});}
        if(oldCount!=rows.size())emit countChanged();
        emit selectionChanged();
    }
    void appendQueue(const QVariantList &value, const QString &query) {
        allRows.append(value);
        append(filtered(value, query));
    }
    QVariantList allRows;
signals:
    void countChanged();
    void selectionChanged();
private:
    int selection = -1;
    QVariantList rows;
};

// Property-level notification keeps a position tick from rebuilding unrelated
// lists, lyric delegates, settings controls or theme bindings.
class PresentationMap final : public QQmlPropertyMap {
    Q_OBJECT
public:
    explicit PresentationMap(QObject *parent) : QQmlPropertyMap(this, parent) {}
protected:
    QVariant updateValue(const QString &key, const QVariant &) override { return value(key); }
};
class Backend final : public QObject {
    Q_OBJECT
    Q_PROPERTY(QQmlPropertyMap *state READ viewState CONSTANT)
    Q_PROPERTY(TrackModel *queue READ queue CONSTANT)
    Q_PROPERTY(TrackModel *library READ library CONSTANT)
    Q_PROPERTY(TrackModel *feed READ feed CONSTANT)
    Q_PROPERTY(TrackModel *choices READ choices CONSTANT)
    Q_PROPERTY(QVariantList sections READ sections NOTIFY sectionsChanged)
public:
    explicit Backend(Dispatch callback) : dispatch(callback), queueModel(this), libraryModel(this), feedModel(this), choicesModel(this), presentation(this) {
        stateMap = {{"title", "Для тебя"}, {"page", "home"}, {"loading", true}, {"sections", QVariantList{}},
                    {"current", QVariantMap{}}, {"position", 0.0}, {"duration", 0.0}, {"paused", true},
                    {"accountGeneration", QString("0")}, {"volume", 70.0}, {"repeat", "off"}, {"status", "Загружаем музыку…"}};
        for (auto it = stateMap.begin(); it != stateMap.end(); ++it) presentation.insert(it.key(), it.value());
    }
    QVariantMap state() const { return stateMap; }
    QQmlPropertyMap *viewState() { return &presentation; }
    TrackModel *queue() { return &queueModel; }
    TrackModel *library() { return &libraryModel; }
    TrackModel *feed() { return &feedModel; }
    TrackModel *choices() { return &choicesModel; }
    Q_INVOKABLE QString artworkUrl(const QString &key) const { return images.value(key).toString(); }
    Q_INVOKABLE void forgetMissingArtwork(const QString &key, const QString &url) {
        if (url.isEmpty() || artworkUrl(key) != url) return;
        images.remove(key);
        imageSizes.remove(key);
        imagePriorities.remove(key);
        imageOrder.removeAll(key);
    }
    Q_INVOKABLE bool artworkReady(const QString &key, bool large) const {
        return imageSizes.value(key).toInt() >= (large ? 1024 : 256);
    }
    QVariantList sections() const { return feedSections; }
    void stopCommands() { dispatch = nullptr; }
    Q_INVOKABLE void command(const QString &action, const QVariantMap &args = {}) {
        if (!dispatch) return;
        auto message = QJsonObject::fromVariantMap(args);
        message["action"] = action;
        message["account"] = stateMap.value("accountGeneration",QString("0")).toString();
        if(action=="seek" && !message.contains("generation"))message["generation"]=stateMap.value("playbackGeneration",QString("0")).toString();
        const auto bytes = QJsonDocument(message).toJson(QJsonDocument::Compact);
        dispatch(bytes.constData(), static_cast<size_t>(bytes.size()));
    }
    Q_INVOKABLE void filterQueue(const QString &text) { queueQuery = text.trimmed(); queueModel.filter(queueQuery); }
    Q_INVOKABLE void setLineHeight(QQuickTextDocument *document,qreal pixels) {
        if(!document || !std::isfinite(pixels) || pixels<1 || pixels>256)return;
        auto *text=document->textDocument();if(!text)return;
        bool changed=false;
        for(auto block=text->begin();block.isValid();block=block.next()) {
            const auto format=block.blockFormat();
            if(format.lineHeightType()!=QTextBlockFormat::FixedHeight || !qFuzzyCompare(format.lineHeight(),pixels)){changed=true;break;}
        }
        if(!changed)return;
        QTextCursor cursor(text);cursor.select(QTextCursor::Document);
        QTextBlockFormat format;format.setLineHeight(pixels,QTextBlockFormat::FixedHeight);cursor.mergeBlockFormat(format);
    }
#ifdef NEISORA_UI_FIXTURES
    Q_INVOKABLE void presentFixture(const QString &json) {if(json.size()<=4*1024*1024)receive(json.toUtf8());}
    Q_INVOKABLE bool releaseFixtureGraphics(QQuickWindow *window) {
        if(!window || !window->property("fixtureRendering").toBool())return false;
        connect(window,&QQuickWindow::sceneGraphInvalidated,this,[this]{emit windowRequested(QStringLiteral("fixture-scene-invalidated"));},Qt::QueuedConnection);
        connect(window,&QQuickWindow::sceneGraphInitialized,this,[this]{emit windowRequested(QStringLiteral("fixture-scene-initialized"));},Qt::QueuedConnection);
        window->setPersistentGraphics(false);
        window->setPersistentSceneGraph(false);
        window->hide();
        window->releaseResources();
        return true;
    }
    Q_INVOKABLE void captureFixture(QQuickWindow *window,const QString &path) {
        if(window && window->property("fixtureRendering").toBool() && path.startsWith("/tmp/neisora-qt-") && path.endsWith(".png"))captureWindow(window,path,[this,path](bool saved){emit fixtureCaptured(path,saved);});
    }
    Q_INVOKABLE bool clickFixture(QQuickWindow *window,const QString &name) {return window && window->property("fixtureRendering").toBool() && clickControl(window,name.toUtf8().constData(),.5);}
    Q_INVOKABLE bool revealFixture(QQuickWindow *window,const QString &name) {
        if(!window || !window->property("fixtureRendering").toBool())return false;
        window->grabWindow(); // Settle resize/polish on an unexposed workspace.
        QQuickItem *target=nullptr;
        std::function<void(QQuickItem *)> find=[&](QQuickItem *item){if(target)return;if(item->objectName()==name){target=item;return;}for(auto *child:item->childItems())find(child);};
        find(window->contentItem());if(!target)return false;
        auto *parent=target->parentItem();
        while(parent && parent->metaObject()->indexOfProperty("contentY")==-1)parent=parent->parentItem();
        if(!parent)return false;
        auto *content=qvariant_cast<QQuickItem *>(parent->property("contentItem"));if(!content)return false;
        const auto y=target->mapToItem(content,QPointF(0,0)).y();
        return parent->setProperty("contentY",qBound(0.,y,qMax(0.,parent->property("contentHeight").toDouble()-parent->height())));
    }
#endif
    void setClockVisible(bool visible) {
        clockVisible = visible;
        if (visible && pendingPosition.isValid()) {
            const auto position = pendingPosition;
            pendingPosition.clear();
            if (pendingGeneration != playerViewGeneration) return;
            stateMap.insert(QStringLiteral("position"), position);
            presentation.insert(QStringLiteral("position"), position);
        }
    }
    void playback(quint64 generation, double position, double duration, double volume,
                  bool paused, bool buffering, bool active) {
        if (generation < playerViewGeneration) return;
        playerViewGeneration = generation;
        // Keep the generic state path's notification rules without building a
        // JSON document or a QVariantMap for every clock sample.
        auto put = [this](const QString &key, const QVariant &value) {
            if (stateMap.value(key) == value) return false;
            stateMap.insert(key, value);
            presentation.insert(key, value);
            return true;
        };
        bool changed = put(QStringLiteral("active"), active);
        changed |= put(QStringLiteral("buffering"), buffering);
        changed |= put(QStringLiteral("duration"), duration);
        changed |= put(QStringLiteral("paused"), paused);
        if (clockVisible) {
            put(QStringLiteral("position"), position);
        } else {
            // Audio, MPRIS, listening history and session saves stay live in
            // Rust. A hidden slider needs just the last sample on return.
            pendingPosition = position;
            pendingGeneration = generation;
        }
        changed |= put(QStringLiteral("volume"), volume);
        if (changed) emit stateChanged();
    }
    void receive(const QByteArray &bytes) {
        auto event = QJsonDocument::fromJson(bytes).object();
        if(event.contains("playIntent")) {
            auto generation=event["playIntent"].toString().toULongLong();
            if(generation<playIntentGeneration)return;
            playIntentGeneration=generation;
        }
        if(event.contains("accountGeneration")) {
            auto generation=event["accountGeneration"].toString().toULongLong();
            if(generation<accountViewGeneration)return;
            accountViewGeneration=generation;
        }
        if(event.contains("playbackGeneration")) {
            auto generation=event["playbackGeneration"].toString().toULongLong();
            if(generation<playerViewGeneration)return;
            playerViewGeneration=generation;
        }
        if (event.contains("viewGeneration")) {
            const auto request = event["viewGeneration"].toString().toULongLong();
            if (request < viewGeneration) return;
            viewGeneration = request;
        }
        if(event.contains("banGeneration")) {
            const auto request=event["banGeneration"].toString().toULongLong();
            if(request<banGeneration)return;
            banGeneration=request;
        }
        if(event.contains("choicesGeneration")) {
            const auto request=event["choicesGeneration"].toString().toULongLong();
            if(request<choicesGeneration)return;
            choicesGeneration=request;
        }
        if(event["type"]=="level") {emit audioLevel(event["rms"].toDouble(),event["peak"].toDouble());return;}
        if (event["type"] == "window") {
            if(event["action"]=="share-opened" && event["url"].toString()!=stateMap.value("shareUrl").toString())return;
            emit windowRequested(event["action"].toString()); return;
        }
        if (event["type"] == "open-share") {
            const auto target = event["url"].toString();
            if (target.isEmpty() || target != stateMap.value("shareUrl").toString()) return;
            const QUrl url(target, QUrl::StrictMode);
            const bool allowed = url.isValid() && url.scheme() == "https"
                && (url.host() == "music.youtube.com" || url.host() == "www.youtube.com")
                && url.userInfo().isEmpty() && url.port(443) == 443;
            const bool opened = allowed && QDesktopServices::openUrl(url);
            if (target != stateMap.value("shareUrl").toString()) return;
            stateMap["shareError"] = opened ? "" : "Не удалось открыть ссылку. Попробуй ещё раз.";
            emit stateChanged();
            if (opened) emit windowRequested("share-opened");
            return;
        }
        if (event["type"] == "clipboard") {
            const auto field=event["stateField"].toString(),text=event["text"].toString();
            if(field=="shareCopied" && stateMap.value("shareUrl").toString()!=text)return;
            if(field=="multiCopied" && stateMap.value("multi").toMap().value("invite").toString()!=text)return;
            if(field=="diagnosticsCopied" && stateMap.value("diagnostics").toString()!=text)return;
            auto *clipboard=QGuiApplication::clipboard();clipboard->setText(text);
            const bool copied=clipboard->ownsClipboard();
            event["state"]=QJsonObject{{field,copied},{"notice",copied ? "" : "Не удалось получить доступ к буферу обмена. Попробуй ещё раз."}};
        }
        if (event["type"] == "append-sections") {
            auto sections=event["sections"].toArray().toVariantList();
            feedSections.append(sections); feedModel.append(feedRows(sections)); emit sectionsChanged();
        }
        if (event["type"] == "choices") {
            auto rows=event["items"].toArray().toVariantList();
            if(event["append"].toBool()) choicesModel.append(rows); else choicesModel.replace(rows);
        }
        if (event["type"] == "library-start") {incomingAppend=event["append"].toBool();incomingLibrary.clear();return;}
        if (event["type"] == "library-chunk") {incomingLibrary.append(event["items"].toArray().toVariantList());return;}
        if (event["type"] == "library-end") {
            // Commit a complete snapshot once: appending a page or refreshing
            // metadata must retain existing delegates, focus and scroll position.
            if(incomingAppend && libraryViewGeneration==viewGeneration) libraryModel.append(incomingLibrary);
            else if(libraryViewGeneration==viewGeneration)libraryModel.reconcile(incomingLibrary,"key");
            else {libraryViewGeneration=viewGeneration;libraryModel.replace(incomingLibrary);}
            incomingLibrary.clear();
        }
        if (event["type"] == "library") {
            const auto rows = event["items"].toArray().toVariantList();
            if (event["append"].toBool()) libraryModel.append(rows); else libraryModel.replace(rows);
        }
        if (event["type"] == "artwork") {
            const auto key=event["key"].toString();
            const int size=event["size"].toInt(256),priority=event["priority"].toInt();
            if(imagePriorities.value(key).toInt()>priority || imagePriorities.value(key).toInt()==priority && imageSizes.value(key).toInt()>size)return;
            const auto url = event["url"].toString();
            const bool changed = artworkUrl(key) != url;
            images.insert(key,url);imageSizes.insert(key,size);imagePriorities.insert(key,priority);
            imageOrder.removeAll(key);imageOrder.append(key);
            if(images.size()>512) {
                auto removed=imageOrder.takeFirst();
                // The visible player cover must survive long browsing sessions.
                if(removed==stateMap.value("current").toMap().value("image").toString() && !imageOrder.isEmpty()){imageOrder.append(removed);removed=imageOrder.takeFirst();}
                images.remove(removed);imageSizes.remove(removed);imagePriorities.remove(removed);
                emit artworkChanged(removed, QString{});
            }
            if (changed) emit artworkChanged(key, url);
            return;
        }
        if (event["type"] == "queue-start") {incomingQueue.clear();incomingQueueState=event["state"].toObject().toVariantMap();return;}
        if (event["type"] == "queue-chunk") {incomingQueue.append(event["items"].toArray().toVariantList());return;}
        if (event["type"] == "queue-end") {queueModel.setQueue(incomingQueue,queueQuery,incomingQueueState.value("queueIndex").toInt());event["state"]=QJsonObject::fromVariantMap(incomingQueueState);incomingQueue.clear();incomingQueueState.clear();}
        if (event["type"] == "queue") {
            incomingQueue.clear(); incomingQueueState.clear();
            queueModel.allRows = event["items"].toArray().toVariantList();
            queueModel.filter(queueQuery);
        }
        auto patch = event["state"].toObject().toVariantMap();
        if (event["type"] == "queue-selection")
            queueModel.selectOccurrence(stateMap.value("queueIndex").toInt(), patch.value("queueIndex").toInt());
        if (patch.contains("page") && patch.value("page").toString() != "local") {
            if (libraryModel.rowCount()) libraryModel.replace({});
            incomingLibrary.clear();
        }
        if (patch.contains("sections")) {
            feedSections = patch.take("sections").toList();
            feedModel.replace(feedRows(feedSections));
            emit sectionsChanged(); emit feedReset();
        }
        // The property map already notifies position bindings. Avoid waking page,
        // queue selection and local-filter handlers just to advance the clock.
        bool clockOnly = patch.contains("position");
        if (clockOnly) pendingPosition.clear();
        for (auto it = patch.cbegin(); it != patch.cend(); ++it) {
            if (stateMap.value(it.key()) == it.value()) continue;
            if (it.key() != "position") clockOnly = false;
            stateMap.insert(it.key(), it.value());
            presentation.insert(it.key(), it.value());
        }
        if (!clockOnly) emit stateChanged();
    }
signals:
#ifdef NEISORA_UI_FIXTURES
    void fixtureCaptured(const QString &path,bool saved);
#endif
    void windowRequested(const QString &action);
    void stateChanged();
    void artworkChanged(const QString &key, const QString &url);
    void sectionsChanged();
    void feedReset();
    void audioLevel(double rms,double peak);
private:
    bool clockVisible = true;
    QVariant pendingPosition;
    quint64 pendingGeneration = 0;
    Dispatch dispatch;
    static QVariantList feedRows(const QVariantList &sections) {
        QVariantList rows;
        for (const auto &value : sections) {
            auto section=value.toMap();
            rows.append(QVariantMap{{"data",section}});
        }
        return rows;
    }
    TrackModel queueModel, libraryModel, feedModel, choicesModel;
    PresentationMap presentation;
    quint64 banGeneration = 0, libraryViewGeneration = 0, choicesGeneration = 0, viewGeneration = 0, playerViewGeneration = 0, accountViewGeneration = 0, playIntentGeneration = 0;
    QVariantMap stateMap, images,imageSizes,imagePriorities;
    QStringList imageOrder;
    QVariantList feedSections;
    QString queueQuery;
    QVariantList incomingQueue, incomingLibrary;
    bool incomingAppend=false;
    QVariantMap incomingQueueState;
};

static std::mutex bridgeMutex;
static Backend *bridge = nullptr;

extern "C" void neisora_qt_playback(uint64_t generation, double position, double duration,
                                     double volume, bool paused, bool buffering, bool active) {
    std::lock_guard<std::mutex> guard(bridgeMutex);
    if (auto *receiver = bridge) {
        QMetaObject::invokeMethod(receiver, [=] {
            receiver->playback(generation, position, duration, volume, paused, buffering, active);
        }, Qt::QueuedConnection);
    }
}

extern "C" void neisora_qt_level(double rms, double peak) {
    std::lock_guard<std::mutex> guard(bridgeMutex);
    if (auto *receiver = bridge) {
        QMetaObject::invokeMethod(receiver, [=] { emit receiver->audioLevel(rms, peak); },
                                  Qt::QueuedConnection);
    }
}

// Rust may publish from a Tokio worker. Qt copies the payload and delivers it on
// the GUI thread; QObject destruction cancels outstanding queued deliveries.
extern "C" void neisora_qt_publish(const char *data, size_t size) {
    if (!data || size > 4 * 1024 * 1024) return;
    const QByteArray bytes(data, static_cast<qsizetype>(size));
    std::lock_guard<std::mutex> guard(bridgeMutex);
    if (bridge) {
        auto *receiver = bridge;
        QMetaObject::invokeMethod(receiver, [receiver, bytes] { receiver->receive(bytes); }, Qt::QueuedConnection);
    }
}

static void captureWindow(QQuickWindow *window, const QString &path,std::function<void(bool)> completed) {
    // On an unexposed Wayland workspace grabWindow can read the previous-size
    // swapchain. Grab the actual root scene at its current size instead.
    const auto capture = window->contentItem()->grabToImage(window->size() * window->devicePixelRatio());
    if (!capture) { qWarning("Qt capture failed to schedule"); if(completed)completed(false); return; }
    QObject::connect(capture.data(), &QQuickItemGrabResult::ready, window, [capture, path, completed] {
        const bool saved=capture->saveToFile(path);
        if (!saved) qWarning("Qt capture failed to save");
        if(completed)completed(saved);
    }, Qt::SingleShotConnection);
    // Hidden workspaces do not deliver regular frame callbacks. Force one render
    // so Qt can finish the item capture; discard the stale swapchain readback.
    window->grabWindow();
}

static bool mouseControl(QQuickWindow *window, const char *name, QEvent::Type type, double fraction,double offsetY=0,Qt::MouseButtons buttons=Qt::LeftButton) {
    // Hidden workspaces can defer the polish which creates ListView delegates.
    // Exercise the current layout, rather than a stale or unpopulated list.
    window->grabWindow();
    QQuickItem *item=nullptr;
    // Virtualized delegates are visual children; their QObject ownership may
    // belong to the delegate model instead of the window.
    QList<QQuickItem *> pending{window->contentItem()},candidates;
    const auto target=QString::fromLatin1(name);
    while(!pending.isEmpty()){auto *current=pending.takeLast();if(current->objectName()==target)candidates.append(current);pending.append(current->childItems());}
    for(auto *candidate:candidates) {
        // Hover may reveal an action which deliberately rejects clicks while
        // hidden. A move without held buttons must still reach its parent row.
        if(!candidate->isVisible() || (!candidate->isEnabled() && type!=QEvent::MouseMove) || candidate->width()<=0)continue;
        const auto center=candidate->mapToScene(QPointF(candidate->width()/2,candidate->height()/2));
        if(!window->contentItem()->contains(center))continue;
        bool clipped=false;
        for(auto *parent=candidate->parentItem();parent;parent=parent->parentItem())if(parent->clip() && !parent->contains(parent->mapFromScene(center))){clipped=true;break;}
        if(!clipped){item=candidate;break;}
    }
    if (!item) return false;
    const auto point=item->mapToScene(QPointF(item->width()*fraction,item->height()/2+offsetY));
    const QPointF global=window->mapToGlobal(point.toPoint());
    if(type==QEvent::MouseMove && buttons==Qt::NoButton) {
        QEnterEvent enter(point,point,global);
        QGuiApplication::sendEvent(window,&enter);
    }
    QMouseEvent event(type,point,global,type==QEvent::MouseMove ? Qt::NoButton : Qt::LeftButton,type==QEvent::MouseButtonRelease ? Qt::NoButton : buttons,Qt::NoModifier);
    QGuiApplication::sendEvent(window,&event);return true;
}
static bool clickControl(QQuickWindow *window, const char *name, double fraction=0.5) {
    return mouseControl(window,name,QEvent::MouseButtonPress,fraction) && mouseControl(window,name,QEvent::MouseButtonRelease,fraction);
}

// This shell uses Qt Multimedia for output discovery only. Avoid loading
// CUDA/VA-API video codecs during the first QMediaDevices query. Qt Quick
// still selects its GPU normally, and libmpv owns the audio decoder.
extern "C" void neisora_qt_memory_defaults() {
#ifdef Q_OS_LINUX
    for (const char *key : {"QT_FFMPEG_DECODING_HW_DEVICE_TYPES", "QT_FFMPEG_ENCODING_HW_DEVICE_TYPES"}) {
        if (!std::getenv(key)) qputenv(key, ",");
    }
#endif
#ifdef __GLIBC__
    // Limit fragmentation across short-lived decoder and artwork threads.
    // Keep large temporary allocations separately releasable after a burst.
    if (!std::getenv("GLIBC_TUNABLES") && !std::getenv("MALLOC_ARENA_MAX")
        && !std::getenv("MALLOC_MMAP_THRESHOLD_") && !std::getenv("MALLOC_TRIM_THRESHOLD_")) {
        mallopt(M_ARENA_MAX, 4);
        mallopt(M_MMAP_THRESHOLD, 128 * 1024);
        mallopt(M_TRIM_THRESHOLD, 128 * 1024);
    }
#endif
}

void registerVisualizer();
static void initializeResources() { Q_INIT_RESOURCE(resources);Q_INIT_RESOURCE(visualizer_shaders); }

extern "C" int neisora_qt_run(Dispatch dispatch, const char *captureDirectory, const char *qmlEntry, bool checkPackage) {
    initializeResources();
    // Match the reference CSS's antialiased text. Desktop GL otherwise chooses
    // LCD distance-field glyphs, leaving colored edges on dark/translucent UI.
    // Keep an explicit Qt debugging override; this affects this process only.
    if(qEnvironmentVariableIsEmpty("QSG_DISTANCEFIELD_ANTIALIASING"))
        qputenv("QSG_DISTANCEFIELD_ANTIALIASING","gray");
    int argc = 1;
    char name[] = "neisora-qt";
    char *argv[] = {name, nullptr};
#ifdef Q_OS_WIN
    // Use Qt's own environment functions before QPA reads the CRT environment.
    // Keep the plugin directory as UTF-16, even for non-ASCII extraction paths.
    wchar_t exe[32768];
    const DWORD length = GetModuleFileNameW(nullptr, exe, 32768);
    char platformFlag[] = "-platform";
    char platformName[] = "windows";
    char *packagedArgs[] = {name, platformFlag, platformName, nullptr};
    if (length && length < 32768) {
        const auto dir = QFileInfo(QString::fromWCharArray(exe, length)).absoluteDir();
        if (dir.exists("qt.conf")) {
            for (const char *key : {"QT_PLUGIN_PATH", "QT_QPA_PLATFORM_PLUGIN_PATH",
                                    "QML_IMPORT_PATH", "QML2_IMPORT_PATH"})
                qunsetenv(key);
            qputenv("QT_QPA_PLATFORM", "windows");
            QCoreApplication::setLibraryPaths({dir.absolutePath()});
            argc = 3;
        }
    }
    QGuiApplication app(argc, argc == 3 ? packagedArgs : argv);
#else
    QGuiApplication app(argc, argv);
#endif
    // Qt adopts the desktop locale; libmpv requires C numeric parsing.
    std::setlocale(LC_NUMERIC, "C");
    QGuiApplication::setApplicationName("neisora-qt");
    QGuiApplication::setApplicationDisplayName("neisora");
    QGuiApplication::setWindowIcon(QIcon(":/app-icon.png"));
    QGuiApplication::setDesktopFileName("local.kumite.vesper");
    QQuickStyle::setStyle("Basic");
    // Qt Quick uses this hint for mouse detents. Precision touchpad pixel
    // deltas and native momentum continue to go directly to Flickable.
    auto *hints = QGuiApplication::styleHints();
    if (hints->wheelScrollLines() > 0 && hints->wheelScrollLines() < 6)
        hints->setWheelScrollLines(6);

    auto font=app.font();
    font.setStyleStrategy(QFont::StyleStrategy(font.styleStrategy() | QFont::NoSubpixelAntialias));
    const auto inter = QFontDatabase::addApplicationFont(QStringLiteral(":/InterVariable.ttf"));
    const auto families = QFontDatabase::applicationFontFamilies(inter);
    if (!families.isEmpty()) {
        font.setStyleName({});
        font.setFamily(families.first());
    }
    app.setFont(font);
    Backend backend(dispatch);
    QObject::connect(&app, &QCoreApplication::aboutToQuit, &backend, &Backend::stopCommands);
#ifdef __GLIBC__
    // Coalesce feed replacements. Wait for old QML delegates to be deleted
    // and avoid a heap walk during the transition or each playback tick.
    QTimer reclaim;
    reclaim.setSingleShot(true);
    reclaim.setInterval(2500);
    QObject::connect(&backend, &Backend::feedReset, &reclaim, [&reclaim] { reclaim.start(); });
    QObject::connect(&reclaim, &QTimer::timeout, &reclaim, [] { malloc_trim(0); });
#endif
    {
        std::lock_guard<std::mutex> guard(bridgeMutex);
        bridge = &backend;
    }
    qmlRegisterSingletonType(QUrl(qmlEntry && *qmlEntry ? QUrl::fromLocalFile(QFileInfo(QString::fromUtf8(qmlEntry)).dir().filePath("Theme.qml")) : QUrl("qrc:/Theme.qml")), "Neisora", 1, 0, "Theme");
    // Observe the desktop default without opening an audio output. mpv keeps
    // exclusive ownership of playback. Only an opaque ID goes to storage.
    QMediaDevices devices;
    auto systemOutput=[&backend] {
        const auto output=QMediaDevices::defaultAudioOutput();
        const auto id=output.id();
        const auto key=id.isEmpty() ? QString() : QString::fromLatin1(
            QCryptographicHash::hash(id,QCryptographicHash::Sha256).toHex());
        backend.viewState()->insert("systemOutputName",output.description().left(160));
        backend.command("system-output",{{"key",key}});
    };
    QObject::connect(&devices,&QMediaDevices::audioOutputsChanged,&backend,systemOutput);
    QTimer::singleShot(0,&backend,systemOutput);
    registerVisualizer();
    QQmlApplicationEngine engine;
    engine.rootContext()->setContextProperty("backend", &backend);
    engine.load(qmlEntry && *qmlEntry ? QUrl::fromLocalFile(QString::fromUtf8(qmlEntry)) : QUrl("qrc:/Main.qml"));
    if (engine.rootObjects().isEmpty()) {
        backend.stopCommands();
        std::lock_guard<std::mutex> guard(bridgeMutex);
        bridge = nullptr;
        return 1;
    }
    // Keep resources through short task switches. A hidden surface can drop
    // both scene graph and device resources. Qt recreates them on exposure.
    if (auto *surface = qobject_cast<QQuickWindow *>(engine.rootObjects().first())) {
        auto *idle = new QTimer(surface);
        idle->setSingleShot(true);
        idle->setInterval(4000);
        QObject::connect(surface, &QWindow::visibilityChanged, idle, [idle, surface, &backend](QWindow::Visibility v) {
            backend.setClockVisible(v != QWindow::Hidden && v != QWindow::Minimized);
            if (v == QWindow::Hidden || v == QWindow::Minimized) idle->start();
            else {
                idle->stop();
                surface->setPersistentGraphics(true);
                surface->setPersistentSceneGraph(true);
            }
        });
        QObject::connect(idle, &QTimer::timeout, &engine, [surface, &engine] {
            if (surface->isExposed() || (surface->isVisible() && surface->windowState() != Qt::WindowMinimized)) return;
            surface->setPersistentGraphics(false);
            surface->setPersistentSceneGraph(false);
            surface->releaseResources();
            engine.collectGarbage();
#ifdef __GLIBC__
            QTimer::singleShot(400, surface, [surface] {
                if (!surface->isExposed()) malloc_trim(0);
            });
#endif
        });
    }
    const auto autoHome = engine.rootObjects().first()->property("autoHome");
    QTimer::singleShot(0,Qt::PreciseTimer, &backend, [&backend, autoHome] { backend.command("initialize"); if (!autoHome.isValid() || autoHome.toBool()) backend.command("home"); });
    int smokeFailures = 0;
    bool interruptedRemote = false;
    if (captureDirectory && *captureDirectory) {
        const QString destination = QString::fromUtf8(captureDirectory);
        QDir().mkpath(destination);
        auto *window = qobject_cast<QQuickWindow *>(engine.rootObjects().first());
        window->setProperty("fixtureRendering",true);
        // Explicit disposable-profile smoke run; no focus or global input events.
        if(!window->property("presentationFixture").toBool()) {
        QTimer::singleShot(12000,Qt::PreciseTimer, &app, [window, destination] { captureWindow(window, destination + "/home.png"); });
        QTimer::singleShot(13000,Qt::PreciseTimer, &app, [window] { window->setProperty("queueOpen", true); });
        QTimer::singleShot(14000,Qt::PreciseTimer, &app, [window, destination] { captureWindow(window, destination + "/queue.png"); });
        QTimer::singleShot(15000,Qt::PreciseTimer, &backend, [&backend] { backend.command("search", {{"query", "Adele"}}); });
        QTimer::singleShot(27800,Qt::PreciseTimer,&app,[window]{mouseControl(window,"queueGrip1",QEvent::MouseMove,.5,0,Qt::NoButton);});
        QTimer::singleShot(28100,Qt::PreciseTimer,&app,[window]{mouseControl(window,"queueGrip1",QEvent::MouseButtonPress,.5);});
        QTimer::singleShot(28200,Qt::PreciseTimer,&app,[window]{mouseControl(window,"queueGrip1",QEvent::MouseMove,.5,62);auto *pane=window->findChild<QObject *>("queueController");if(pane)qInfo("Qt smoke drag state: from=%d to=%d",pane->property("dragFrom").toInt(),pane->property("dragTo").toInt());});
        QTimer::singleShot(28300,Qt::PreciseTimer,&app,[window]{mouseControl(window,"queueGrip1",QEvent::MouseButtonRelease,.5,62);});
        QTimer::singleShot(28800,Qt::PreciseTimer,&app,[&backend,&smokeFailures]{
            if(!backend.queue()->get(1).value("title").toString().endsWith("3")){++smokeFailures;qWarning("Qt smoke FAIL: native queue drag reorder");}
            backend.command("undo-queue");
        });
        QTimer::singleShot(29400,Qt::PreciseTimer,&app,[&backend,&smokeFailures]{
            if(!backend.queue()->get(1).value("title").toString().endsWith("2")){++smokeFailures;qWarning("Qt smoke FAIL: undo queue reorder");}
            else qInfo("Qt smoke PASS: native queue drag and undo");
        });
        QTimer::singleShot(26000,Qt::PreciseTimer, &app, [window, destination] { captureWindow(window, destination + "/search.png"); });
        QTimer::singleShot(27000,Qt::PreciseTimer, &backend, [&backend] { backend.command("smoke-play"); });
        QTimer::singleShot(30000,Qt::PreciseTimer, &app, [&backend, &smokeFailures] {
            const auto s = backend.state();
            if (!(s.value("active").toBool() && s.value("position").toDouble() > 1 && s.value("duration").toDouble() > 29)) { ++smokeFailures; qWarning("Qt smoke FAIL: file opened / advancing position"); }
        });
        QTimer::singleShot(31000,Qt::PreciseTimer, &app, [window,&smokeFailures] {
            if(!mouseControl(window,"seekSlider",QEvent::MouseButtonPress,.2)){++smokeFailures;qWarning("Qt smoke FAIL: seek control");}
            QTimer::singleShot(100,Qt::PreciseTimer,window,[window]{mouseControl(window,"seekSlider",QEvent::MouseMove,.4);});
            QTimer::singleShot(400,Qt::PreciseTimer,window,[window,&smokeFailures]{
                const auto *slider=window->findChild<QQuickItem *>("seekSlider");
                const auto value=slider ? slider->property("value").toDouble() : 0;
                if(value<11 || value>13){++smokeFailures;qWarning("Qt smoke FAIL: observed progress overwrote dragged seek");}
            });
            QTimer::singleShot(600,Qt::PreciseTimer,window,[window]{mouseControl(window,"seekSlider",QEvent::MouseButtonRelease,.4);});
        });
        QTimer::singleShot(32500,Qt::PreciseTimer, &app, [window, &backend, &smokeFailures] {
            const auto position = backend.state().value("position").toDouble();
            if (position < 12 || position > 16) { ++smokeFailures; qWarning("Qt smoke FAIL: exact seek"); }
            if (!clickControl(window, "playToggle")) { ++smokeFailures; qWarning("Qt smoke FAIL: pause control"); }
        });
        QTimer::singleShot(34000,Qt::PreciseTimer, &app, [window, &backend, &smokeFailures] {
            if (!backend.state().value("paused").toBool()) { ++smokeFailures; qWarning("Qt smoke FAIL: pause"); }
            if (!clickControl(window, "playToggle")) { ++smokeFailures; qWarning("Qt smoke FAIL: resume control"); }
        });
        QTimer::singleShot(35500,Qt::PreciseTimer, &backend, [&backend] { backend.command("seek", {{"value", 29.0}}); });
        QTimer::singleShot(39000,Qt::PreciseTimer, &app, [window, destination, &backend, &smokeFailures] {
            captureWindow(window, destination + "/playing.png");
            const auto title = backend.state().value("current").toMap().value("title").toString();
            if (!title.endsWith("2")) { ++smokeFailures; qWarning("Qt smoke FAIL: natural EOF advanced queue"); }
            if (!smokeFailures) qInfo("Qt smoke PASS: opened, position, seek, pause/resume, natural EOF");
            window->setProperty("expanded", true);
        });
        QTimer::singleShot(40000,Qt::PreciseTimer, &app, [window,destination,&backend,&smokeFailures] {
            captureWindow(window,destination+"/expanded.png");
            if(!backend.state().value("lyrics").toMap().value("synced").toBool()){++smokeFailures;qWarning("Qt smoke FAIL: indexed LRC in expanded player");}
            auto *visual=window->findChild<QObject *>("nativeVisualizer");
            if(!visual || visual->property("audioEnergy").toDouble()<.01){++smokeFailures;qWarning("Qt smoke FAIL: actual mpv levels in native visualizer");}
            else qInfo("Qt smoke PASS: LRC and actual mpv levels in native visualizer");
        });
        QTimer::singleShot(40200,Qt::PreciseTimer,&backend,[&backend]{backend.command("visualizer-preferences",{{"mode","rings"},{"intensity",.55},{"speed",1.0}});});
        QTimer::singleShot(40400,Qt::PreciseTimer,&app,[window,destination,&smokeFailures]{captureWindow(window,destination+"/expanded-rings.png");auto *visual=window->findChild<QObject *>("nativeVisualizer");if(!visual || visual->property("mode").toString()!="rings"){++smokeFailures;qWarning("Qt smoke FAIL: rings setting in native visualizer");}});
        QTimer::singleShot(40550,Qt::PreciseTimer,&backend,[&backend]{backend.command("visualizer-preferences",{{"mode","waves"},{"intensity",.55},{"speed",1.0}});});
        QTimer::singleShot(40750,Qt::PreciseTimer,&app,[window,destination,&smokeFailures]{captureWindow(window,destination+"/expanded-waves.png");auto *visual=window->findChild<QObject *>("nativeVisualizer");if(!visual || visual->property("mode").toString()!="waves"){++smokeFailures;qWarning("Qt smoke FAIL: waves setting in native visualizer");}});
        QTimer::singleShot(40900,Qt::PreciseTimer,&backend,[&backend]{backend.command("visualizer-preferences",{{"mode","ribbon"},{"intensity",.55},{"speed",1.0}});});
        QTimer::singleShot(41000,Qt::PreciseTimer, &app, [window, &backend] { window->setProperty("expanded", false); backend.command("local"); });
        QTimer::singleShot(44000,Qt::PreciseTimer, &app, [window, destination, &backend, &smokeFailures] {
            captureWindow(window, destination + "/local-library.png");
            if (backend.library()->rowCount() != 1) { ++smokeFailures; qWarning("Qt smoke FAIL: authorized folder index in UI"); return; }
            const auto row = backend.library()->data(backend.library()->index(0), Qt::UserRole).toMap();
            backend.command("play", {{"key", row.value("key")}});
        });
        QTimer::singleShot(47500,Qt::PreciseTimer, &app, [window, &backend, &smokeFailures] {
            const auto s = backend.state();
            if (!(s.value("active").toBool() && s.value("position").toDouble() > 1)) { ++smokeFailures; qWarning("Qt smoke FAIL: indexed track playback"); }
            auto *filter = window->findChild<QObject *>("localFilter");
            if (filter) filter->setProperty("text", "no-such-synthetic-fixture"); else { ++smokeFailures; qWarning("Qt smoke FAIL: local filter control"); }
        });
        QTimer::singleShot(49000,Qt::PreciseTimer, &app, [window, &backend, &smokeFailures] {
            if (backend.library()->rowCount() != 0) { ++smokeFailures; qWarning("Qt smoke FAIL: local filter"); }
            if (auto *filter = window->findChild<QObject *>("localFilter")) filter->setProperty("text", "");
        });
        QTimer::singleShot(51000,Qt::PreciseTimer, &app, [&backend, &smokeFailures] {
            if (backend.library()->rowCount() != 1) { ++smokeFailures; qWarning("Qt smoke FAIL: local filter reset"); }
            if (!smokeFailures) qInfo("Qt smoke PASS: indexed local library, playback, filter/reset");
            backend.command("smoke-remote");
        });
        QTimer::singleShot(53000,Qt::PreciseTimer, &app, [window, &backend] { backend.command("settings"); });
        QTimer::singleShot(55000,Qt::PreciseTimer, &app, [window,destination] { captureWindow(window,destination+"/settings.png"); });
        QTimer::singleShot(56000,Qt::PreciseTimer, &app, [&backend] { backend.command("back"); });
        auto *interruptProbe=new QTimer(&app);interruptProbe->setInterval(100);
        QObject::connect(interruptProbe,&QTimer::timeout,&app,[interruptProbe,&backend,&interruptedRemote] {
            const auto s=backend.state();const auto current=s.value("current").toMap();
            if(!s.value("resolving").toBool() || current.value("source").toString()=="local" || current.value("id").toString().isEmpty())return;
            interruptProbe->stop();interruptedRemote=true;
            backend.command("select",{{"index",0},{"generation",s.value("queueGeneration")}});
            QTimer::singleShot(100,Qt::PreciseTimer,&backend,[&backend]{
                const auto generation=backend.state().value("queueGeneration");
                backend.command("select",{{"index",0},{"generation",generation}});
                // Late clicks from an obsolete or shortened queue must not
                // cancel the valid selection/extraction immediately above.
                backend.command("select",{{"index",0},{"generation","0"}});
                backend.command("select",{{"index",999},{"generation",generation}});
            });
            qInfo("Qt smoke: newer selections interrupted remote resolution");
        });interruptProbe->start();
        QTimer::singleShot(80000,Qt::PreciseTimer, &app, [window, destination, &backend, &smokeFailures] {
            captureWindow(window, destination + "/remote-playing.png");
            const auto s = backend.state();
            const bool playing=s.value("active").toBool() && s.value("position").toDouble()>1 && s.value("current").toMap().value("source").toString()!="local";
            qInfo("Qt smoke remote active: %s",playing ? "yes" : "no");
            if(!playing || !clickControl(window,"playToggle")){++smokeFailures;qWarning("Qt smoke FAIL: public playback/pause");}
        });
        QTimer::singleShot(80750,Qt::PreciseTimer,&app,[&backend,&smokeFailures] {
            if(!backend.state().value("paused").toBool()){++smokeFailures;qWarning("Qt smoke FAIL: public pause");}
            backend.command("seek",{{"value",10.0}});
        });
        QTimer::singleShot(82750,Qt::PreciseTimer,&app,[window,&backend,&smokeFailures] {
            const auto s=backend.state();const auto position=s.value("position").toDouble();
            if(!s.value("paused").toBool() || position<9.5 || position>10.5){++smokeFailures;qWarning("Qt smoke FAIL: exact public seek");}
            if(!clickControl(window,"playToggle")){++smokeFailures;qWarning("Qt smoke FAIL: public resume control");}
        });
        QTimer::singleShot(85750,Qt::PreciseTimer,&app,[&backend,&smokeFailures] {
            const auto s=backend.state();
            if(!s.value("active").toBool() || s.value("paused").toBool() || s.value("position").toDouble()<11){++smokeFailures;qWarning("Qt smoke FAIL: public resume");}
            else qInfo("Qt smoke PASS: public playback, pause, exact seek and resume");
        });
        QTimer::singleShot(86500,Qt::PreciseTimer, &app, &QCoreApplication::quit);
        }
    }
    // A missing platform plugin can leave an error dialog open indefinitely.
    // Require a loaded root window and a responsive event loop for packaging.
    bool packageReady = false;
    if (checkPackage) {
        QTimer::singleShot(1800, &app, [&engine, &packageReady] {
            packageReady = !QGuiApplication::windowIcon().pixmap(32, 32).isNull()
                && !engine.rootObjects().isEmpty()
                && qobject_cast<QQuickWindow *>(engine.rootObjects().first());
            QCoreApplication::quit();
        });
    }
    int result = app.exec();
    if (checkPackage && !packageReady) ++smokeFailures;
    {
        std::lock_guard<std::mutex> guard(bridgeMutex);
        bridge = nullptr;
    }
    // A close can stop the render loop halfway through creation of buffered
    // ListView delegates. Finish queued work before destroying the QML engine.
    if (auto *controller = engine.incubationController();
        controller && controller->incubatingObjectCount() > 0) {
        controller->incubateFor(16);
    }
    QCoreApplication::sendPostedEvents(nullptr, QEvent::DeferredDelete);
    return result == 0 && smokeFailures ? 2 : result;
}
#include "bridge.moc"

// Native scene-graph port of src/Visualizer.svelte and visualizerRenderer.ts.
// Qt owns the RHI shader, geometry and context-loss lifetime; no OpenGL context
// or bitmap canvas is kept by the application.
#include <QQuickItem>
#include <QQuickWindow>
#include <QQmlEngine>
#include <QSGGeometryNode>
#include <QSGMaterial>
#include <QSGMaterialShader>
#include <QElapsedTimer>
#include <QTimer>
#include <QColor>
#include <QVarLengthArray>
#include <QFileSystemWatcher>
#include <QSettings>
#include <QStandardPaths>
#include <QFileInfo>
#include <QPointer>
#include <algorithm>
#include <array>
#include <cmath>
#include <cstring>
#ifdef Q_OS_LINUX
#pragma push_macro("signals")
#undef signals
#include <gio/gio.h>
#pragma pop_macro("signals")
#endif

namespace {
constexpr double pi = 3.14159265358979323846;
struct Vertex { float x, y, edge; };
class StrokeMaterial;
class StrokeShader final : public QSGMaterialShader {
public:
    StrokeShader() {
        setShaderFileName(VertexStage, ":/shaders/visualizer.vert.qsb");
        setShaderFileName(FragmentStage, ":/shaders/visualizer.frag.qsb");
    }
    bool updateUniformData(RenderState &state, QSGMaterial *material, QSGMaterial *) override;
};
class StrokeMaterial final : public QSGMaterial {
public:
    StrokeMaterial() { setFlag(Blending);setFlag(RequiresFullMatrix); }
    QColor color;
    float halfWidth=1, feather=.75f;
    QSGMaterialType *type() const override {static QSGMaterialType type;return &type;}
    QSGMaterialShader *createShader(QSGRendererInterface::RenderMode) const override {return new StrokeShader;}
};
bool StrokeShader::updateUniformData(RenderState &state, QSGMaterial *value, QSGMaterial *) {
    auto *material=static_cast<StrokeMaterial *>(value);
    auto *buffer=state.uniformData();
    std::memcpy(buffer->data(),state.combinedMatrix().constData(),64);
    const float opacity=state.opacity();
    std::memcpy(buffer->data()+64,&opacity,4);
    std::memcpy(buffer->data()+68,&material->halfWidth,4);
    std::memcpy(buffer->data()+72,&material->feather,4);
    const float color[]={float(material->color.redF()),float(material->color.greenF()),float(material->color.blueF()),float(material->color.alphaF())};
    std::memcpy(buffer->data()+80,color,16);
    return true;
}
class StrokeNode final : public QSGGeometryNode {
public:
    StrokeNode() {
        static const QSGGeometry::Attribute attributes[]={QSGGeometry::Attribute::create(0,2,QSGGeometry::FloatType,true),QSGGeometry::Attribute::create(1,1,QSGGeometry::FloatType)};
        static const QSGGeometry::AttributeSet layout={2,sizeof(Vertex),attributes};
        auto *mesh=new QSGGeometry(layout,0);
        mesh->setDrawingMode(QSGGeometry::DrawTriangleStrip);
        mesh->setVertexDataPattern(QSGGeometry::DynamicPattern);
        setGeometry(mesh);setFlag(OwnsGeometry);setMaterial(new StrokeMaterial);setFlag(OwnsMaterial);
    }
};
}

class VisualizerItem : public QQuickItem {
    Q_OBJECT
    Q_PROPERTY(QString mode READ mode WRITE setMode NOTIFY parametersChanged)
    Q_PROPERTY(QColor accent READ accent WRITE setAccent NOTIFY parametersChanged)
    Q_PROPERTY(double sensitivity READ sensitivity WRITE setSensitivity NOTIFY parametersChanged)
    Q_PROPERTY(double intensity READ intensity WRITE setIntensity NOTIFY parametersChanged)
    Q_PROPERTY(double speed READ speed WRITE setSpeed NOTIFY parametersChanged)
    Q_PROPERTY(bool running READ running WRITE setRunning NOTIFY runningChanged)
    Q_PROPERTY(bool analysisEnabled READ analysisEnabled NOTIFY analysisEnabledChanged)
    Q_PROPERTY(bool surfaceExposed READ surfaceExposed NOTIFY surfaceExposedChanged)
    Q_PROPERTY(bool reducedMotion READ reducedMotion NOTIFY reducedMotionChanged)
    Q_PROPERTY(double audioEnergy READ audioEnergy)
public:
    VisualizerItem() {
        setFlag(ItemHasContents);
        frame.setInterval(16);frame.setTimerType(Qt::PreciseTimer);
        connect(&frame,&QTimer::timeout,this,[this] {
            const auto dt=std::min(.08,clock.restart()/1000.0);
            const bool fresh=requested && received.isValid() && received.elapsed()<450;
            // Contrast short attacks against a slower envelope. No synthetic beat clock.
            const double energy=fresh ? rms : 0;
            average+=(energy-average)*(1-std::exp(-dt/.48));
            const double transient=std::clamp((energy-average)*4.8,0.,1.);
            // Gain after saturation keeps loud masters adjustable. At 100% retain RC4.
            const double soften=(1.-m_sensitivity)*.055;
            const double wanted=m_sensitivity*std::clamp((energy*1.35+transient*.44)*(.4+m_intensity),0.,1.);
            level+=(wanted-level)*(1-std::exp(-dt/(wanted>level ? .022+soften : .145)));
            const double target=fresh ? m_sensitivity*std::min(1.,peak*.52+transient) : 0.;
            attack+=(target-attack)*(1-std::exp(-dt/(target>attack ? .012+soften : .16)));
            phase+=dt*m_speed*((requested ? .28 : 0.)+level+attack*1.4);
            if(!requested && level<.002 && attack<.002) {
                level=attack=average=0;
                frame.stop();
            }
            update();
        });
        connect(this,&QQuickItem::visibleChanged,this,&VisualizerItem::lifecycle);
        connect(this,&QQuickItem::windowChanged,this,[this](QQuickWindow *window) {
            QObject::disconnect(visibilityChangedConnection);
            QObject::disconnect(windowStateChangedConnection);
            if(observed) observed->removeEventFilter(this);
            observed=window;
            if(observed) {
                observed->installEventFilter(this);
                visibilityChangedConnection=connect(observed,&QWindow::visibilityChanged,this,[this]{lifecycle();});
                windowStateChangedConnection=connect(observed,&QWindow::windowStateChanged,this,[this]{lifecycle();});
            }
            lifecycle();
        });
        // Respect Linux reduced-animation preferences without changing them.
#ifdef Q_OS_LINUX
        if(auto *source=g_settings_schema_source_get_default()) {
            if(auto *schema=g_settings_schema_source_lookup(source,"org.gnome.desktop.interface",true)) {
                if(g_settings_schema_has_key(schema,"enable-animations")) {
                    settings=g_settings_new_full(schema,nullptr,nullptr);
                    g_signal_connect(settings,"changed::enable-animations",G_CALLBACK(+[](GSettings *,gchar *,gpointer data) {static_cast<VisualizerItem *>(data)->motionPreference();}),this);
                }
                g_settings_schema_unref(schema);
            }
        }
#endif
        const auto config=QStandardPaths::writableLocation(QStandardPaths::GenericConfigLocation);
        for(const auto &folder:{"gtk-3.0","gtk-4.0"}) {
            auto path=config+"/"+folder+"/settings.ini";motionFiles.append(path);
            if(QFileInfo::exists(path))motionWatcher.addPath(path);
        }
        connect(&motionWatcher,&QFileSystemWatcher::fileChanged,this,[this](const QString &path) {if(QFileInfo::exists(path) && !motionWatcher.files().contains(path))motionWatcher.addPath(path);motionPreference();});
        motionPreference();
    }
    ~VisualizerItem() override {
        frame.stop();if(observed)observed->removeEventFilter(this);
#ifdef Q_OS_LINUX
        if(settings) {g_signal_handlers_disconnect_by_data(settings,this);g_object_unref(settings);}
#endif
    }
    QString mode() const {return m_mode;}
    QColor accent() const {return m_accent;}
    double sensitivity() const {return m_sensitivity;}
    void setSensitivity(double value) {
        value=std::isfinite(value) ? std::clamp(value,0.,1.) : .45;
        if(m_sensitivity==value)return;
        m_sensitivity=value;
        emit parametersChanged();
    }
    double intensity() const {return m_intensity;}
    double speed() const {return m_speed;}
    bool running() const {return requested;}
    bool analysisEnabled() const {return analyzing;}
    bool surfaceExposed() const {return surfaceVisible;}
    bool reducedMotion() const {return reduced;}
    double audioEnergy() const {return level;}
    void setMode(const QString &value) {if(m_mode==value)return;m_mode=value;resetMotion();emit parametersChanged();lifecycle();update();}
    void setAccent(const QColor &value) {if(m_accent==value)return;m_accent=value;emit parametersChanged();update();}
    void setIntensity(double value) {value=std::isfinite(value) ? std::clamp(value,0.0,1.0) : .55;if(m_intensity==value)return;m_intensity=value;emit parametersChanged();update();}
    void setSpeed(double value) {value=std::isfinite(value) ? std::clamp(value,.5,2.0) : 1;if(m_speed==value)return;m_speed=value;emit parametersChanged();}
    void setRunning(bool value) {
        if(requested==value)return;requested=value;
        if(!value){rms=peak=0;received.invalidate();}
        emit runningChanged();lifecycle();update();
    }
    Q_INVOKABLE void setLevels(double value,double maximum) {
        if(!analyzing)return;
        rms=std::isfinite(value) ? std::clamp(value,0.0,1.0) : 0;
        peak=std::isfinite(maximum) ? std::clamp(maximum,0.0,1.0) : 0;received.start();
    }
signals:
    void parametersChanged();
    void runningChanged();
    void analysisEnabledChanged();
    void surfaceExposedChanged();
    void reducedMotionChanged();
protected:
    bool eventFilter(QObject *object,QEvent *event) override {
        if(object==observed && (event->type()==QEvent::Expose || event->type()==QEvent::Show || event->type()==QEvent::Hide || event->type()==QEvent::WindowStateChange || event->type()==QEvent::DynamicPropertyChange))lifecycle();
        return QQuickItem::eventFilter(object,event);
    }
    void geometryChange(const QRectF &now,const QRectF &before) override {QQuickItem::geometryChange(now,before);update();}
    QSGNode *updatePaintNode(QSGNode *old,UpdatePaintNodeData *) override {
        if(!surfaceVisible || m_mode=="off" || reduced || width()<=0 || height()<=0) {delete old;return nullptr;}
        auto *root=old ? old : new QSGNode;
        const bool rings=m_mode=="rings";
        const bool orbit=m_mode=="orbit", dunes=m_mode=="dunes";
        const bool closed=rings || orbit;
        const bool ribbon=m_mode=="ribbon";
        constexpr int segments=256;
        static const auto circle=[] {
            std::array<QPointF,segments+1> points;
            for(int i=0;i<=segments;++i) {
                const double angle=double(i)/segments*pi*2;
                points[i]=QPointF(std::cos(angle),std::sin(angle));
            }
            return points;
        }();
        const int count=orbit ? 11 : dunes ? 19 : rings ? 5 : ribbon ? 8 : 4;
        while(root->childCount()>count) {auto *node=root->lastChild();root->removeChildNode(node);delete node;}
        while(root->childCount()<count)root->appendChildNode(new StrokeNode);
        const double w=width(),h=height(),scale=w/640;
        const float feather=.75f/(window() ? window()->devicePixelRatio() : 1);
        int line=0;
        for(auto *child=root->firstChild();child;child=child->nextSibling(),++line) {
            auto *node=static_cast<StrokeNode *>(child);auto *material=static_cast<StrokeMaterial *>(node->material());
            const int points=closed ? segments : 160;
            QVarLengthArray<QPointF,257> path;path.reserve(points+1);
            const double tilt=phase*.32+line*.165;
            const double c=orbit ? std::cos(tilt) : 0, s=orbit ? std::sin(tilt) : 0;
            const double rx=std::min(w,h)*(.37+.009*line+.09*level+.055*attack);
            const double ry=orbit ? rx*(.48+.19*std::sin(phase+line*.32)+.10*attack) : 0;
            for(int n=0;n<=points;++n) {
                const double t=double(n)/points;
                if(orbit) {
                    const double x=rx*circle[n].x(), y=ry*circle[n].y();
                    path.append(QPointF(w*.32+x*c-y*s,h*.51+y*c+x*s));
                }else if(dunes) {
                    const double z=double(line)/(count-1), u=t*9+phase*.85-z*3;
                    const double ridge=std::sin(u)+.42*std::cos(u*1.65-phase*2+z);
                    const double envelope=(.07+.14*level+.105*attack)*(1-.55*z);
                    path.append(QPointF(t*w,h*(.50+.47*z+ridge*envelope)));
                }else if(rings) {
                    const double angle=t*pi*2;
                    const double radius=std::min(w,h)*(.18+line*.053+attack*.086)+std::sin(angle*5+phase*2+line)*level*h*.071;
                    path.append(QPointF(w*.36+circle[n].x()*radius,h*.55+circle[n].y()*radius));
                }else {
                    const double wave=std::sin(t*pi*(ribbon ? 3 : 5)-phase*2+line*.4);
                    path.append(QPointF(t*w,h*(.64+line*.017)+wave*std::sin(t*pi)*h*(.035+level*.265)+std::sin(t*9+phase+line*.15)*attack*h*.085));
                }
            }
            material->halfWidth=float((dunes ? 1.05+line*.045 : orbit ? 1.35+level : rings ? 1.5+attack*2 : ribbon ? 2 : 2.5)*scale/2);
            material->feather=feather;material->color=m_accent;
            material->color.setAlphaF(std::clamp(m_intensity*(.15+level*.34+attack*.31)*(rings ? 1-line*.12 : 1-double(line)/(count+2)),0.0,1.0));
            auto *geometry=node->geometry();
            if(geometry->vertexCount()!=path.size()*2)geometry->allocate(path.size()*2);
            auto *vertices=static_cast<Vertex *>(geometry->vertexData());
            const double extent=material->halfWidth+feather;
            for(int n=0;n<path.size();++n) {
                const auto before=path[n ? n-1 : closed ? path.size()-2 : 0];
                const auto after=path[n+1<path.size() ? n+1 : closed ? 1 : path.size()-1];
                const auto delta=after-before;const double length=std::max(.0001,std::hypot(delta.x(),delta.y()));
                for(int side=0;side<2;++side) {
                    const double edge=side ? extent : -extent;
                    vertices[n*2+side]={float(path[n].x()-delta.y()/length*edge),float(path[n].y()+delta.x()/length*edge),float(edge)};
                }
            }
            node->markDirty(QSGNode::DirtyGeometry|QSGNode::DirtyMaterial);
        }
        return root;
    }
private:
    void resetMotion(){phase=level=attack=average=0;clock.start();}
    void lifecycle() {
        // Some Wayland compositors retain exposure while acknowledging a
        // minimize request. Stop analysis and frame generation explicitly.
        const bool minimized=observed && (observed->visibility()==QWindow::Minimized || observed->windowState()==Qt::WindowMinimized);
        const bool exposed=observed && !minimized && (observed->isExposed() || observed->property("fixtureRendering").toBool());
        const bool visibleSurface=isVisible() && exposed;
        if(surfaceVisible!=visibleSurface){surfaceVisible=visibleSurface;emit surfaceExposedChanged();}
        const bool next=requested && visibleSurface && !reduced && m_mode!="off";
        if(next!=analyzing) {analyzing=next;emit analysisEnabledChanged();update();}
        if(analyzing || (visibleSurface && !reduced && m_mode!="off" && (level>.002 || attack>.002))) {if(!frame.isActive()){clock.start();frame.start();}}
        else {frame.stop();level=attack=average=0;}
    }
    void motionPreference() {
        bool value=false;
#ifdef Q_OS_LINUX
        if(settings)value=!g_settings_get_boolean(settings,"enable-animations");
#endif
        for(const auto &path:motionFiles) {
            const QFileInfo file(path);if(!file.isFile() || file.size()>1024*1024)continue;
            QSettings gtk(path,QSettings::IniFormat);value=value || !gtk.value("Settings/gtk-enable-animations",true).toBool();
        }
        if(reduced!=value){reduced=value;emit reducedMotionChanged();lifecycle();}
    }
    QString m_mode="ribbon";
    QColor m_accent="#d5c6ff";
    double m_sensitivity=.45,m_intensity=.55,m_speed=1,level=0,attack=0,average=0,phase=0,rms=0,peak=0;
    bool requested=false,analyzing=false,reduced=false,surfaceVisible=false;
    QTimer frame;QElapsedTimer clock,received;
    QPointer<QQuickWindow> observed;
    QMetaObject::Connection visibilityChangedConnection,windowStateChangedConnection;
    QFileSystemWatcher motionWatcher;QStringList motionFiles;
#ifdef Q_OS_LINUX
    GSettings *settings=nullptr;
#endif
};

void registerVisualizer() {qmlRegisterType<VisualizerItem>("Neisora",1,0,"NativeVisualizer");}
#include "visualizer.moc"

import QtQuick
import QtQuick.Window
Item {
    id:frame
    required property var window
    visible:window.visibility!==Window.Maximized && window.visibility!==Window.FullScreen
    Repeater {
        model:[{edges:Qt.LeftEdge,cursor:Qt.SizeHorCursor,x:0,y:10,w:6,h:frame.height-20},{edges:Qt.RightEdge,cursor:Qt.SizeHorCursor,x:frame.width-6,y:10,w:6,h:frame.height-20},{edges:Qt.TopEdge,cursor:Qt.SizeVerCursor,x:10,y:0,w:frame.width-20,h:6},{edges:Qt.BottomEdge,cursor:Qt.SizeVerCursor,x:10,y:frame.height-6,w:frame.width-20,h:6},{edges:Qt.TopEdge|Qt.LeftEdge,cursor:Qt.SizeFDiagCursor,x:0,y:0,w:10,h:10},{edges:Qt.TopEdge|Qt.RightEdge,cursor:Qt.SizeBDiagCursor,x:frame.width-10,y:0,w:10,h:10},{edges:Qt.BottomEdge|Qt.LeftEdge,cursor:Qt.SizeBDiagCursor,x:0,y:frame.height-10,w:10,h:10},{edges:Qt.BottomEdge|Qt.RightEdge,cursor:Qt.SizeFDiagCursor,x:frame.width-10,y:frame.height-10,w:10,h:10}]
        MouseArea {
            required property var modelData
            x:modelData.x;y:modelData.y;width:modelData.w;height:modelData.h
            cursorShape:modelData.cursor;acceptedButtons:Qt.LeftButton
            onPressed:frame.window.startSystemResize(modelData.edges)
        }
    }
}

import Neisora 1.0
import QtQuick
Column {
    id:skeleton
    spacing:0
    Rectangle {width:parent.width;height:280;radius:17;color:"#06ffffff"}
    Item {width:1;height:36}
    Rectangle {width:200;height:20;radius:9;color:"#06ffffff"}
    Item {width:1;height:18}
    Row {width:parent.width;spacing:16
        Repeater {model:5
            Column {width:(skeleton.width-64)/5;spacing:0
                Rectangle {width:parent.width;height:width;radius:9;color:"#06ffffff"}
                Item {width:1;height:15}
                Rectangle {width:parent.width*.85;height:11;radius:9;color:"#06ffffff"}
                Item {width:1;height:9}
                Rectangle {width:parent.width*.65;height:8;radius:9;color:"#06ffffff"}
            }
        }
    }
}

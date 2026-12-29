// SPDX-FileCopyrightText: 2026 Leven OS contributors
// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import Design
import EditorApp.Core

// Tabs of open texts; dot = unsaved changes, drag to reorder
Item {
    id: tabs
    readonly property real tabWidth: Math.max(120, Math.min(220, (width - addButton.width - Tokens.space1) / Math.max(1, Editor.count)))
    implicitHeight: Tokens.sizeControl
    ListView {
        id: list
        width: Math.min(contentWidth, tabs.width - addButton.width - Tokens.space1); height: parent.height
        orientation: ListView.Horizontal
        model: Editor
        currentIndex: Editor.is_active
        clip: true
        interactive: false
        boundsBehavior: Flickable.StopAtBounds
        highlightMoveDuration: Tokens.durationSmall
        Accessible.role: Accessible.PageTabList
        Accessible.name: qsTr("Open texts")
        onCurrentIndexChanged: Qt.callLater(() => positionViewAtIndex(currentIndex, ListView.Contain))
        onWidthChanged: Qt.callLater(() => positionViewAtIndex(currentIndex, ListView.Contain))
        moveDisplaced: Transition { NumberAnimation { property: "x"; duration: Tokens.durationSmall; easing.type: Easing.BezierSpline; easing.bezierCurve: Tokens.moveCurve } }
        delegate: Item {
            id: spot
            required property int index
            required property var card
            readonly property bool chosenItem: index === Editor.is_active
            width: tabs.tabWidth; height: list.height
            z: stroke.active ? 2 : 1
            DragHandler {
                id: stroke
                property real grabbed: 0
                target: null
                yAxis.enabled: false
                enabled: Editor.count > 1
                onActiveChanged: if (active) { grabbed = spot.mapFromItem(null, centroid.scenePressPosition).x; Editor.is_active = spot.index }
                readonly property real destination: active ? Math.max(0, Math.min(list.contentWidth - spot.width, list.mapFromItem(null, centroid.scenePosition).x + list.contentX - grabbed)) : 0
                onDestinationChanged: if (active) { const i = Math.round(destination / spot.width); if (i !== spot.index) Editor.relocate(spot.index, i) }
            }
            PushButton {
                id: body
                x: stroke.active ? stroke.destination - spot.x : 0
                Behavior on x { enabled: !stroke.active; NumberAnimation { duration: Tokens.durationSmall; easing.type: Easing.BezierSpline; easing.bezierCurve: Tokens.moveCurve } }
                width: parent.width - 2; height: parent.height
                chosen: spot.chosenItem; quiet: true
                backdrop: stroke.active ? Tokens.raised : "transparent"
                hintLabel: spot.card.path || spot.card.label
                tooltip: spot.card.path !== ""
                Accessible.role: Accessible.PageTab
                Accessible.name: spot.card.changed ? qsTr("%1, not saved").arg(spot.card.label) : spot.card.label
                Accessible.selected: spot.chosenItem
                onTapped: Editor.is_active = spot.index
                onMiddle: Editor.closeUp(spot.index)
                HoverHandler { id: above }
                TextLabel {
                    anchors { left: parent.left; right: cross.left; leftMargin: Tokens.space3; rightMargin: Tokens.space1; verticalCenter: parent.verticalCenter }
                    text: spot.card.label; elide: Text.ElideMiddle; maximumLineCount: 1
                    styleName: spot.chosenItem ? "emphasis" : "text"
                    color: spot.chosenItem ? Tokens.text : Tokens.text2
                }
                Rectangle {
                    anchors.centerIn: cross
                    visible: spot.card.changed && !cross.visible
                    width: Tokens.space2; height: width; radius: width / 2
                    color: spot.chosenItem ? Tokens.text : Tokens.text2
                }
                IconButton {
                    id: cross
                    anchors { right: parent.right; rightMargin: Tokens.space1; verticalCenter: parent.verticalCenter }
                    width: Tokens.space5 + Tokens.space1; height: width; corner: Tokens.radiusXs
                    character: "closeAction"; extent: 12; hintLabel: qsTr("Close tab"); tooltip: false
                    activeFocusOnTab: false
                    visible: above.hovered || (spot.chosenItem && !spot.card.changed)
                    onTapped: Editor.closeUp(spot.index)
                }
            }
        }
        WheelHandler {
            acceptedDevices: PointerDevice.Mouse | PointerDevice.TouchPad
            onWheel: u => list.contentX = Math.max(0, Math.min(list.contentWidth - list.width, list.contentX - (u.angleDelta.y || u.angleDelta.x)))
        }
    }
    IconButton { id: addButton; anchors { left: list.right; leftMargin: Tokens.space1 } character: "plus"; hintLabel: qsTr("New tab"); onTapped: Editor.freshOne() }
}

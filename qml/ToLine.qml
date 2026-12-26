// SPDX-FileCopyrightText: 2026 Leven OS contributors
// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import Design
import EditorApp.Core

Rectangle {
    id: panel
    required property Card card
    signal closed()
    width: 280; height: Tokens.sizeControl + 2 * Tokens.space1
    radius: Tokens.radiusL
    color: Tokens.raised
    visible: false
    function open_up() { pole.text = ""; visible = true; pole.takeFocus() }
    function closeUp() { if (!visible) return; visible = false; closed() }
    MouseArea { anchors.fill: parent; acceptedButtons: Qt.AllButtons }
    Field {
        id: pole
        anchors { left: parent.left; right: cross.left; margins: Tokens.space1; verticalCenter: parent.verticalCenter }
        hint: panel.card ? qsTr("Line 1 to %1").arg(panel.card.line_count.toLocaleString(Qt.locale(), "f", 0)) : ""
        input.validator: RegularExpressionValidator { regularExpression: /[0-9]{0,9}/ }
        onConfirmed: t => { if (t) panel.card.toLine(parseInt(t)); panel.closeUp() }
        onCancelled: panel.closeUp()
    }
    IconButton { id: cross; anchors { right: parent.right; rightMargin: Tokens.space1; verticalCenter: parent.verticalCenter } character: "closeAction"; extent: 16; hintLabel: qsTr("Close"); onTapped: panel.closeUp() }
}

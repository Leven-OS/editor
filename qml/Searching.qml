// SPDX-FileCopyrightText: 2026 Leven OS contributors
// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import Design
import EditorApp.Core

Rectangle {
    id: panel
    required property Card card
    property bool replacing: false
    signal closed()
    readonly property bool error: card && pole.text !== "" && !card.isSearching && (card.expressionError !== "" || (card.match_count === 0 && card.replaced < 0))
    width: Math.min(480, parent ? parent.width - 2 * Tokens.space4 : 480)
    height: column.height + 2 * Tokens.space1
    radius: Tokens.radiusL
    color: Tokens.raised
    visible: false
    function open_up(replacement) {
        if (replacement) replacing = true
        const v = card.chosenCount > 0 && card.chosenCount < 200 ? card.chosenText() : ""
        card.beginSearch()
        if (v && v.indexOf("\n") < 0) pole.text = v
        visible = true
        pole.takeFocus(); pole.input.selectAll()
        search()
    }
    function closeUp() { if (!visible) return; visible = false; waiting.stop(); if (card) card.cancelSearch(); closed() }
    function search() { waiting.stop(); if (card && visible) card.search(pole.text, extent.is_on, whole_word.is_on, expression.is_on) }
    function following(forward) { if (waiting.running) search(); else if (card) card.followingMatch(forward) }
    property Card previous: null
    onCardChanged: { if (previous && visible) previous.cancelSearch(); previous = card; if (visible && card) { card.beginSearch(); search() } }
    Connections { target: panel.card; function onStatusChanged() { if (panel.visible && panel.card.status === Card.IsDone && !panel.card.saving && panel.card.match_count === 0) panel.search() } }
    Timer { id: waiting; interval: 150; onTriggered: panel.search() }
    MouseArea { anchors.fill: parent; acceptedButtons: Qt.AllButtons; onWheel: u => u.accepted = true }
    Column {
        id: column
        x: Tokens.space1; y: Tokens.space1; width: parent.width - 2 * Tokens.space1; spacing: Tokens.space1
        Item {
            width: parent.width; height: Tokens.sizeControl
            Field {
                id: pole
                anchors { left: parent.left; right: controls.left; rightMargin: Tokens.space1 }
                character: "searchField"; hint: qsTr("Find"); error: panel.error
                input.anchors.rightMargin: options.width + count.width + Tokens.space3
                input.onTextEdited: waiting.restart()
                input.KeyNavigation.tab: panel.replacing ? instead.input : null
                onConfirmed: panel.following(true)
                onCancelled: panel.closeUp()
                TextLabel {
                    id: count
                    anchors { right: options.left; rightMargin: Tokens.space1; verticalCenter: parent.verticalCenter }
                    styleName: "male"; font.features: ({ "tnum": 1 })
                    readonly property string moc: panel.card && panel.card.match_count >= 1000000 ? "+" : ""
                    text: !panel.card || pole.text === "" ? "" : panel.card.expressionError !== "" ? qsTr("Invalid expression")
                        : panel.card.replaced >= 0 ? qsTr("Replaced: %1").arg(panel.card.replaced.toLocaleString(Qt.locale(), "f", 0))
                        : panel.card.match_count > 0 ? (panel.card.matchOrder > 0 ? qsTr("%1 of %2").arg(panel.card.matchOrder.toLocaleString(Qt.locale(), "f", 0)).arg(panel.card.match_count.toLocaleString(Qt.locale(), "f", 0) + moc) : panel.card.match_count.toLocaleString(Qt.locale(), "f", 0) + moc)
                        : panel.card.isSearching ? "" : qsTr("Not found")
                }
                Row {
                    id: options
                    anchors { right: parent.right; rightMargin: 2; verticalCenter: parent.verticalCenter }
                    Toggle { id: extent; marker: "Aa"; hintLabel: qsTr("Match case"); onIs_onChanged: panel.search() }
                    Toggle { id: whole_word; marker: "|ab|"; hintLabel: qsTr("Whole words"); onIs_onChanged: panel.search() }
                    Toggle { id: expression; marker: ".*"; hintLabel: qsTr("Regular expression"); onIs_onChanged: panel.search() }
                }
            }
            Row {
                id: controls
                anchors.right: parent.right
                IconButton { character: "up"; hintLabel: qsTr("Previous match"); enabled: panel.card && panel.card.match_count > 0; onTapped: panel.following(false) }
                IconButton { character: "down"; hintLabel: qsTr("Next match"); enabled: panel.card && panel.card.match_count > 0; onTapped: panel.following(true) }
                IconButton { character: "closeAction"; hintLabel: qsTr("Close search"); extent: 16; onTapped: panel.closeUp() }
            }
        }
        TextLabel {
            visible: panel.card && panel.card.expressionError !== "" && pole.text !== ""
            x: Tokens.space3; width: parent.width - 2 * Tokens.space3
            styleName: "male"; color: Tokens.error; wrapMode: Text.Wrap
            text: panel.card ? panel.card.expressionError : ""
        }
        Item {
            visible: panel.replacing
            width: parent.width; height: Tokens.sizeControl
            Field {
                id: instead
                anchors { left: parent.left; right: buttonList.left; rightMargin: Tokens.space1 }
                hint: qsTr("Replace with")
                onConfirmed: panel.card.replace(text)
                onCancelled: panel.closeUp()
            }
            Row {
                id: buttonList
                anchors.right: parent.right
                spacing: Tokens.space1
                readonly property bool isPossible: panel.card && !panel.card.readOnly && panel.card.match_count > 0
                TextButton { text: qsTr("Replace"); enabled: buttonList.isPossible; hintLabel: text; onTapped: panel.card.replace(instead.text) }
                TextButton { text: qsTr("Replace all"); enabled: buttonList.isPossible; hintLabel: text; onTapped: panel.card.replaceAll(instead.text) }
            }
        }
    }
}

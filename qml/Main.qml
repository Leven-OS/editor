// SPDX-FileCopyrightText: 2026 Leven OS contributors
// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import QtQuick.Dialogs
import Design
import EditorApp.Core

AppWindow {
    id: window
    readonly property Card card: Editor.card
    readonly property bool isDone: card && card.status === Card.IsDone
    readonly property bool typingNow: activeFocusItem instanceof TextInput
    title: card ? qsTr("%1 – Text Editor").arg(card.label) : qsTr("Text Editor")
    minimumWidth: 640; minimumHeight: 420
    visible: true

    property int beforeFull: Window.Windowed
    function wholeScreen() { if (visibility === Window.FullScreen) visibility = beforeFull; else { beforeFull = visibility; visibility = Window.FullScreen } }
    onClosing: Editor.terminate()
    onActiveChanged: if (active) Editor.checkFiles()
    onCardChanged: { hiddenNotice.text = ""; Qt.callLater(toText) }
    Component.onCompleted: toText()
    function toText() { if (!searching.visible && !toLine.visible) canvas.forceActiveFocus() }

    Connections {
        target: Editor
        function onCloseWindow() { window.close() }
        function onToFront() { window.show(); window.raise(); window.requestActivate() }
        function onTabClosed(label) { hiddenNotice.text = qsTr("“%1” was closed. Its unsaved text is kept.").arg(label); hideLater.restart() }
    }

    function save() { if (!isDone) return; if (card.path === "" || card.readOnly) saveAs(); else card.save() }
    function saveAs() { if (!isDone) return; destination.card = card; destination.currentFolder = Editor.pickerFolder(); destination.selectedFile = destination.currentFolder + "/" + encodeURIComponent(card.suggestedName); destination.open() }
    function zoom_in(o) { Editor.extent = o === 0 ? 15 : Editor.extent + o }

    Shortcut { sequences: ["Ctrl+N", "Ctrl+T"]; onActivated: Editor.freshOne() }
    Shortcut { sequences: ["Ctrl+O"]; onActivated: selection.open_up() }
    Shortcut { sequences: ["Ctrl+S"]; onActivated: window.save() }
    Shortcut { sequences: ["Ctrl+Shift+S"]; onActivated: window.saveAs() }
    Shortcut { sequences: ["Ctrl+W"]; onActivated: Editor.closeUp(Editor.is_active) }
    Shortcut { sequences: ["Ctrl+Q"]; onActivated: window.close() }
    Shortcut { sequences: ["Ctrl+Shift+T"]; enabled: Editor.canRestore; onActivated: Editor.restoreClosed() }
    Shortcut { sequences: ["Ctrl+Tab", "Ctrl+PgDown"]; onActivated: Editor.following(1) }
    Shortcut { sequences: ["Ctrl+Shift+Tab", "Ctrl+PgUp"]; onActivated: Editor.following(-1) }
    Shortcut { sequences: ["Ctrl+F"]; enabled: window.isDone; onActivated: { toLine.closeUp(); searching.open_up(false) } }
    Shortcut { sequences: ["Ctrl+H"]; enabled: window.isDone; onActivated: { toLine.closeUp(); searching.open_up(true) } }
    Shortcut { sequences: ["F3"]; enabled: searching.visible; onActivated: searching.following(true) }
    Shortcut { sequences: ["Shift+F3", "Shift+Return"]; enabled: searching.visible && (window.typingNow || !canvas.activeFocus); onActivated: searching.following(false) }
    Shortcut { sequences: ["Ctrl+G", "Ctrl+L"]; enabled: window.isDone; onActivated: { searching.closeUp(); toLine.open_up() } }
    Shortcut { sequences: ["Ctrl++", "Ctrl+=", "Ctrl+Num++"]; onActivated: window.zoom_in(1) }
    Shortcut { sequences: ["Ctrl+-", "Ctrl+Num+-"]; onActivated: window.zoom_in(-1) }
    Shortcut { sequences: ["Ctrl+0"]; onActivated: window.zoom_in(0) }
    Shortcut { sequences: ["F11"]; onActivated: window.wholeScreen() }
    Shortcut { sequences: ["Menu", "Shift+F10"]; enabled: window.isDone && !window.typingNow; onActivated: { const p = canvas.cursorSpot(); window.textMenu(p.x, p.y) } }
    Shortcut {
        sequences: ["Escape"]
        enabled: menu.visible || searching.visible || toLine.visible || window.visibility === Window.FullScreen
        onActivated: menu.visible ? menu.closeUp() : searching.visible ? searching.closeUp() : toLine.visible ? toLine.closeUp() : window.wholeScreen()
    }

    FileDialog {
        id: selection
        title: qsTr("Open a text")
        fileMode: FileDialog.OpenFiles
        nameFilters: [qsTr("All files") + " (*)", qsTr("Texts") + " (*.txt *.md *.log *.csv)"]
        function open_up() { currentFolder = Editor.pickerFolder(); open() }
        onAccepted: Editor.open_up(selectedFiles)
    }
    FileDialog {
        id: destination
        property Card card
        title: qsTr("Save the text as")
        fileMode: FileDialog.SaveFile
        nameFilters: [qsTr("All files") + " (*)"]
        onAccepted: if (card) card.saveAs(selectedFile)
    }

    ToolbarRow {
        id: toolRow
        IconButton { id: openButton; anchors.verticalCenter: parent.verticalCenter; character: "folder"; hintLabel: qsTr("Open…"); onTapped: selection.open_up() }
        Tabs { anchors { left: openButton.right; right: toRight.left; leftMargin: Tokens.space1; rightMargin: Tokens.space2; verticalCenter: parent.verticalCenter } height: Tokens.sizeControl }
        Row {
            id: toRight
            anchors { right: parent.right; verticalCenter: parent.verticalCenter }
            spacing: Tokens.space1
            TextButton { text: qsTr("Save"); hintLabel: text; enabled: window.isDone && !window.card.saving && window.card.changed; onTapped: window.save() }
            IconButton { character: "searchField"; hintLabel: qsTr("Find and replace"); enabled: window.isDone; chosen: searching.visible; onTapped: { toLine.closeUp(); searching.visible ? searching.closeUp() : searching.open_up(false) } }
            IconButton { id: following; character: "following"; hintLabel: qsTr("More"); onTapped: window.openMenu(following, window.mainMenu()) }
        }
    }

    Notice {
        id: bar
        anchors { left: parent.left; right: parent.right; top: toolRow.bottom; leftMargin: Tokens.space3; rightMargin: Tokens.space3 }
        kind: status === Card.SaveError || status === Card.CannotWrite || status === Card.BackupFailed ? "error" : status === Card.ChangedOnDisk ? "warning" : "info"
        readonly property int status: window.isDone ? window.card.telling : Card.Nothing
        text: status !== Card.Nothing ? window.card.tellingText : ""
        readonly property var action: {
            const k = window.card
            switch (status) {
            case Card.ReadOnly: return [{ text: qsTr("Save a copy…"), action: () => window.saveAs() }]
            case Card.NotText: return [{ text: qsTr("Edit anyway"), action: () => k.editAnyway() }]
            case Card.ChangedOnDisk: return [{ text: qsTr("Load from disk"), action: () => k.loadFromDisk() }, { text: qsTr("Overwrite with my text"), action: () => k.save(true) }]
            case Card.SaveError: return [{ text: qsTr("Save elsewhere…"), action: () => window.saveAs() }]
            case Card.CannotWrite: return [{ text: qsTr("Save in UTF-8"), action: () => { k.saveIn(0); window.save() } }]
            default: return []
            }
        }
        onClosed: window.card.closeTelling()
        Repeater {
            model: bar.action
            delegate: TextButton { required property var modelData; text: modelData.text; onTapped: modelData.action() }
        }
    }

    Rectangle {
        id: center
        anchors { left: parent.left; right: parent.right; top: bar.bottom; bottom: statusBar.top }
        color: Tokens.backdrop
        clip: true
        TextCanvas {
            id: canvas
            anchors { fill: parent; rightMargin: verticalBar.visible ? verticalBar.width : 0 }
            clip: true
            visible: window.isDone
            card: window.card
            wrapLines: Editor.wrapLines; lineNumbers: Editor.lineNumbers; extent: Editor.extent
            monospace: window.card && window.card.code ? Editor.monospaceCode : Editor.monospaceText
            weightText: Tokens.weightText; weightStrong: Tokens.weightStrong; margin: Tokens.space4
            colors: ({ text: Tokens.text, muted: Tokens.text2, accent: Tokens.accent, warning: Tokens.warning, error: Tokens.error, backdrop: Tokens.backdrop, selection: Tokens.fill })
            activeFocusOnTab: true
            Accessible.role: Accessible.EditableText
            Accessible.name: window.card ? window.card.label : ""
            onRightClick: (x, y) => window.textMenu(x, y)
            onZoom_in: o => window.zoom_in(o)
        }
        Offset { id: verticalBar; anchors { right: parent.right; top: parent.top; bottom: parent.bottom } visible: canvas.visible && total > window + 1; place: canvas.offset; total: canvas.total; window: canvas.height; onTo: p => canvas.toOffset(p) }
        Offset { vertical: false; anchors { left: parent.left; right: verticalBar.left; bottom: parent.bottom } visible: canvas.visible && total > window + 1; place: canvas.offsetX; total: canvas.totalX; window: canvas.winX; onTo: p => canvas.toOffsetX(p) }

        Column {
            x: Tokens.space4; y: Tokens.space4; width: parent.width - 2 * Tokens.space4; spacing: Tokens.space3
            visible: window.card && !window.isDone && (window.card.status === Card.Failure || longWait.uz)
            TextLabel { width: parent.width; wrapMode: Text.Wrap; text: !window.card ? "" : window.card.status === Card.Failure ? window.card.tellingText : qsTr("Opening… %1 %").arg(Math.round(window.card.per_mille / 10)) }
            TextButton { visible: window.card && window.card.status === Card.Failure; text: qsTr("Try again"); hintLabel: text; onTapped: window.card.load() }
            TextButton { visible: window.card && window.card.status === Card.Loading && veryLongWait.uz; text: qsTr("Cancel"); hintLabel: text; onTapped: window.card.cancelLoading() }
            Timer { id: longWait; property bool uz: false; interval: 300; running: window.card && window.card.status === Card.Loading; onRunningChanged: uz = false; onTriggered: uz = true }
            Timer { id: veryLongWait; property bool uz: false; interval: 5000; running: longWait.running || longWait.uz; onRunningChanged: if (running) uz = false; onTriggered: uz = true }
        }

        Searching { id: searching; card: window.card; anchors { right: parent.right; top: parent.top; rightMargin: Tokens.space4; topMargin: Tokens.space2 } onClosed: canvas.forceActiveFocus() }
        ToLine { id: toLine; card: window.card; anchors { right: parent.right; top: parent.top; rightMargin: Tokens.space4; topMargin: Tokens.space2 } onClosed: canvas.forceActiveFocus() }
        Rectangle {
            id: hiddenNotice
            property string text
            visible: text !== ""
            anchors { left: parent.left; bottom: parent.bottom; margins: Tokens.space4 }
            width: Math.min(parent.width - 2 * Tokens.space4, tellBox.implicitWidth + undoButton.width + 2 * Tokens.space4); height: Tokens.sizeControl + 2 * Tokens.space1
            radius: Tokens.radiusL; color: Tokens.raised
            Accessible.role: Accessible.AlertMessage
            Accessible.name: text
            Timer { id: hideLater; interval: 10000; onTriggered: hiddenNotice.text = "" }
            TextLabel { id: tellBox; anchors { left: parent.left; right: undoButton.left; leftMargin: Tokens.space4; rightMargin: Tokens.space3; verticalCenter: parent.verticalCenter } text: hiddenNotice.text; elide: Text.ElideMiddle }
            TextButton { id: undoButton; anchors { right: parent.right; rightMargin: Tokens.space1; verticalCenter: parent.verticalCenter } text: qsTr("Bring back"); hintLabel: text; onTapped: { hiddenNotice.text = ""; Editor.restoreClosed() } }
        }
        DropArea {
            anchors.fill: parent
            onEntered: u => u.accepted = u.hasUrls
            onDropped: u => { if (u.hasUrls) { Editor.open_up(u.urls); u.accept(Qt.CopyAction) } }
            Rectangle { anchors.fill: parent; visible: parent.containsDrag; color: "transparent"; border { width: Tokens.focusWidth; color: Tokens.accent } }
        }
    }

    StatusLine {
        id: statusBar
        anchors.bottom: parent.bottom
        function n(x) { return x.toLocaleString(Qt.locale(), "f", 0) }
        text: !window.isDone ? "" : window.card.saving && savingDelay.uz ? qsTr("Saving…")
            : window.card.chosenCount > 0 ? qsTr("Selected characters: %1, words: %2").arg(n(window.card.chosenCount)).arg(n(window.card.word_count))
            : qsTr("Line %1, column %2").arg(n(window.card.line)).arg(n(window.card.column))
        toRight: !window.isDone ? "" : (window.card.chosenCount > 0 ? "" : qsTr("Words: %1").arg(n(window.card.word_count)) + "   ·   ") + window.card.encodingTitle + "   ·   " + window.card.lineEndingsTitle
        Timer { id: savingDelay; property bool uz: false; interval: 300; running: window.card && window.card.saving; onRunningChanged: uz = false; onTriggered: uz = true }
    }

    function openMenu(u, entries) { tooltip(null); menu.entries = entries; menu.reveal(u, u.width - menu.breadth, u.height + Tokens.space1, "") }
    function mainMenu() {
        const m = isDone, k = card, code = m && k.code
        return [
            { text: qsTr("Save as…"), hotkey: "Ctrl+Shift+S", is_off: !m, action: () => window.saveAs() },
            { text: qsTr("Bring back closed tab"), hotkey: "Ctrl+Shift+T", is_off: !Editor.canRestore, action: () => Editor.restoreClosed() },
            { text: qsTr("Undo"), hotkey: "Ctrl+Z", separated: true, is_off: !m || !k.canUndo, action: () => k.back() },
            { text: qsTr("Redo"), hotkey: "Ctrl+Shift+Z", is_off: !m || !k.canRedo, action: () => k.again() },
            { text: qsTr("Go to line…"), hotkey: "Ctrl+G", is_off: !m, action: () => { searching.closeUp(); toLine.open_up() } },
            { text: qsTr("Wrap lines"), separated: true, isChecked: Editor.wrapLines, action: () => Editor.wrapLines = !Editor.wrapLines },
            { text: qsTr("Line numbers"), isChecked: Editor.lineNumbers, action: () => Editor.lineNumbers = !Editor.lineNumbers },
            { text: qsTr("Typewriter font"), isChecked: canvas.monospace, action: () => Editor.setMonospace(code, !canvas.monospace) },
            { text: qsTr("Default text size"), hotkey: "Ctrl+0", is_off: Editor.extent === 15, action: () => window.zoom_in(0) },
            { text: qsTr("Encoding and line endings…"), separated: true, is_off: !m, action: () => window.openMenu(following, window.encodingMenu()) }
        ]
    }
    function encodingMenu() {
        const k = card, ne = k.readOnly
        const saveOption = (text, i) => ({ text: qsTr("Save in %1").arg(text), isChecked: k.encoding === i, is_off: ne, action: () => k.saveIn(i) })
        const readOption = (text, i) => ({ text: qsTr("Read again as %1").arg(text), is_off: k.path === "" || k.changed, action: () => k.readAs(i) })
        return [
            saveOption("UTF-8", 0), saveOption("UTF-16", 4), saveOption("Windows-1250", 6), saveOption("ISO 8859-2", 7),
            { text: qsTr("Linux line endings"), separated: true, isChecked: k.line_endings === 0, is_off: ne, action: () => k.setLineEndings(0) },
            { text: qsTr("Windows line endings"), isChecked: k.line_endings === 1, is_off: ne, action: () => k.setLineEndings(1) },
            Object.assign(readOption("UTF-8", 0), { separated: true }), readOption("Windows-1250", 6), readOption("ISO 8859-2", 7)
        ]
    }
    function textMenu(x, y) {
        const canWrite = !card.readOnly, v = card.chosenCount > 0
        menu.entries = [
            { text: qsTr("Undo"), hotkey: "Ctrl+Z", is_off: !card.canUndo, action: () => card.back() },
            { text: qsTr("Redo"), hotkey: "Ctrl+Shift+Z", is_off: !card.canRedo, action: () => card.again() },
            { text: qsTr("Cut"), hotkey: "Ctrl+X", separated: true, is_off: !v || !canWrite, action: () => canvas.cut() },
            { text: qsTr("Copy"), hotkey: "Ctrl+C", is_off: !v, action: () => canvas.copy() },
            { text: qsTr("Paste"), hotkey: "Ctrl+V", is_off: !canWrite, action: () => canvas.insert() },
            { text: qsTr("Select all"), hotkey: "Ctrl+A", action: () => card.selectAll() },
            { text: qsTr("Find"), hotkey: "Ctrl+F", separated: true, action: () => { toLine.closeUp(); searching.open_up(false) } },
            { text: qsTr("Delete"), separated: true, is_off: !v || !canWrite, action: () => canvas.eraseSelection() }
        ]
        menu.reveal(canvas, x, y, "")
    }
    PopupMenu { id: menu; breadth: 300; onVisibleChanged: if (!visible) Qt.callLater(window.toText) }
}

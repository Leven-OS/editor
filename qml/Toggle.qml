// SPDX-FileCopyrightText: 2026 Leven OS contributors
// SPDX-License-Identifier: GPL-3.0-or-later
import QtQuick
import Design

PushButton {
    id: element
    property string marker
    property bool is_on: false
    width: Tokens.sizeTargetMin; height: Tokens.sizeTargetMin
    chosen: is_on
    tooltip: true
    Accessible.role: Accessible.CheckBox
    Accessible.checkable: true
    Accessible.checked: is_on
    onTapped: is_on = !is_on
    TextLabel { anchors.centerIn: parent; text: element.marker; styleName: "male"; color: element.is_on ? Tokens.accent : Tokens.text }
}

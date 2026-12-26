// SPDX-FileCopyrightText: 2026 Leven OS contributors
// SPDX-License-Identifier: GPL-3.0-or-later
#include "editor.h"
#include "canvas.h"
#include "launches.h"
#include <unistd.h>

int main(int argc, char **argv)
{
    return runApp(argc, argv, "editor", "EditorApp", [](QApplication &app, QQmlApplicationEngine &) {
        app.setApplicationVersion(fromRust(core::version()));
        auto *editor = new Editor(&app);
        if (!editor->begin(app.arguments().mid(1)))
            _exit(0);
        qmlRegisterSingletonInstance("EditorApp.Core", 1, 0, "Editor", editor);
        qmlRegisterUncreatableType<Card>("EditorApp.Core", 1, 0, "Card", QStringLiteral("Provided by Editor"));
        qmlRegisterType<Canvas>("EditorApp.Core", 1, 0, "TextCanvas");
    });
}

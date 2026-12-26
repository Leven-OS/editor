// SPDX-FileCopyrightText: 2026 Leven OS contributors
// SPDX-License-Identifier: GPL-3.0-or-later
#pragma once
#include "rust/cxx.h"
#include "leven-editor-core/src/lib.rs.h"
#include <QCoreApplication>
#include <QPointer>
#include <QString>
#include <QThreadPool>
#include <memory>

inline QString fromRust(const rust::String &t) { return QString::fromUtf8(t.data(), qsizetype(t.size())); }
// QString may hold lone surrogates, conversion replaces them so the text stays valid
struct ToRust {
    explicit ToRust(QStringView t) : data(t.toUtf8()) {}
    operator rust::Str() const { return rust::Str(data.constData(), size_t(data.size())); }
    QByteArray data;
};
inline rust::String stringValue(QStringView t) { const ToRust d(t); return rust::String(d.data.constData(), size_t(d.data.size())); }

template<typename Work, typename Done>
void inBackground(QObject *receiver, Work work, Done done)
{
    QThreadPool::globalInstance()->start([receiver = QPointer(receiver), work = std::move(work), done = std::move(done)] {
        auto result = std::make_shared<decltype(work())>(work());
        QMetaObject::invokeMethod(qApp, [receiver, done, result] { if (receiver) done(*result); }, Qt::QueuedConnection);
    });
}
template<typename T> std::shared_ptr<T> share(T &&b) { return std::make_shared<T>(std::move(b)); }

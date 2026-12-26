// SPDX-FileCopyrightText: 2026 Leven OS contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// Text for screen readers; Qt does not know what the canvas draws itself
#include "canvas.h"
#include <QAccessibleObject>
#include <QQuickWindow>

namespace {
class CanvasAccessibility : public QAccessibleObject, public QAccessibleTextInterface, public QAccessibleEditableTextInterface
{
public:
    explicit CanvasAccessibility(Canvas *p) : QAccessibleObject(p) {}
    Canvas *p() const { return static_cast<Canvas *>(object()); }
    Card *k() const { Card *k = p()->card(); return k && k->status() == Card::IsDone ? k : nullptr; }

    QAccessibleInterface *parent() const override { return QAccessible::queryAccessibleInterface(p()->window()); }
    QAccessibleInterface *child(int) const override { return nullptr; }
    int childCount() const override { return 0; }
    int indexOfChild(const QAccessibleInterface *) const override { return -1; }
    QAccessible::Role role() const override { return QAccessible::EditableText; }
    QRect rect() const override
    {
        const QRectF r = p()->mapRectToScene(p()->boundingRect());
        return p()->window() ? QRect(p()->window()->mapToGlobal(r.topLeft().toPoint()), r.size().toSize()) : QRect();
    }
    QAccessible::State state() const override
    {
        QAccessible::State s;
        s.focusable = s.multiLine = s.selectableText = true;
        s.focused = p()->hasActiveFocus();
        s.editable = k() && k()->isEditable();
        s.readOnly = !s.editable;
        s.invisible = !p()->isVisible();
        return s;
    }
    QString text(QAccessible::Text t) const override { return t == QAccessible::Name && k() ? k()->label() : QString(); }
    void setText(QAccessible::Text, const QString &) override {}
    void *interface_cast(QAccessible::InterfaceType t) override
    {
        if (t == QAccessible::TextInterface)
            return static_cast<QAccessibleTextInterface *>(this);
        if (t == QAccessible::EditableTextInterface)
            return static_cast<QAccessibleEditableTextInterface *>(this);
        return nullptr;
    }

    void selection(int i, int *a, int *b) const override { *a = *b = 0; if (i == 0 && k()) { *a = int(k()->selectionFrom()); *b = int(k()->selectionEnd()); } }
    int selectionCount() const override { return k() && k()->chosenCount() > 0; }
    void addSelection(int a, int b) override { if (k()) k()->setCursor(size_t(b), size_t(a)); }
    void removeSelection(int) override { if (k()) k()->setCursor(k()->cursor(), k()->cursor()); }
    void setSelection(int, int a, int b) override { addSelection(a, b); }
    int cursorPosition() const override { return k() ? int(k()->cursor()) : 0; }
    void setCursorPosition(int i) override { if (k()) k()->setCursor(size_t(i), size_t(i)); }
    QString text(int a, int b) const override { return k() && b > a ? fromRust(k()->d().text(size_t(a), size_t(b))) : QString(); }
    int characterCount() const override { return k() ? int(k()->d().char_count()) : 0; }
    // The default would request the whole file every time, a line is enough
    QString segment(int pos, QAccessible::TextBoundaryType t, int *a, int *b) const
    {
        *a = *b = 0;
        if (!k())
            return {};
        const auto &d = k()->d();
        const auto r = d.line_at(size_t(std::max(0, pos)));
        const int z = int(d.beginning(r)), end = int(r + 1 < d.line_count() ? d.beginning(r + 1) : d.char_count());
        *a = z;
        *b = end;
        const QString line = text(z, end);
        if (t == QAccessible::CharBoundary) {
            *a = pos;
            *b = std::min(pos + 1, characterCount());
        } else if (t == QAccessible::WordBoundary) {
            const int i = std::clamp(pos - z, 0, int(line.size()));
            int x = i, y = i;
            while (x > 0 && !line[x - 1].isSpace()) --x;
            while (y < line.size() && !line[y].isSpace()) ++y;
            *a = z + x;
            *b = z + y;
        }
        return text(*a, *b);
    }
    QString textAtOffset(int pos, QAccessible::TextBoundaryType t, int *a, int *b) const override { return segment(pos, t, a, b); }
    QString textBeforeOffset(int pos, QAccessible::TextBoundaryType t, int *a, int *b) const override { segment(pos, t, a, b); return *a > 0 ? segment(*a - 1, t, a, b) : QString(); }
    QString textAfterOffset(int pos, QAccessible::TextBoundaryType t, int *a, int *b) const override { segment(pos, t, a, b); return *b < characterCount() ? segment(*b, t, a, b) : QString(); }
    QRect characterRect(int i) const override
    {
        const QRectF r = p()->mapRectToScene(p()->charRectangle(size_t(i)));
        return p()->window() ? QRect(p()->window()->mapToGlobal(r.topLeft().toPoint()), r.size().toSize()) : QRect();
    }
    int offsetAtPoint(const QPoint &b) const override { return int(p()->posAtPoint(p()->mapFromGlobal(QPointF(b)))); }
    void scrollToSubstring(int a, int) override { setCursorPosition(a); }
    QString attributes(int, int *a, int *b) const override { *a = 0; *b = characterCount(); return {}; }

    void deleteText(int a, int b) override { if (k() && b > a) k()->modify(size_t(a), size_t(b - a), {}); }
    void insertText(int a, const QString &t) override { if (k()) k()->modify(size_t(a), 0, t); }
    void replaceText(int a, int b, const QString &t) override { if (k() && b >= a) k()->modify(size_t(a), size_t(b - a), t); }
};
}

void turnOnAccessibility()
{
    static const bool once = [] {
        QAccessible::installFactory([](const QString &className, QObject *o) -> QAccessibleInterface * {
            auto *p = className == QLatin1String("Canvas") ? qobject_cast<Canvas *>(o) : nullptr;
            return p ? new CanvasAccessibility(p) : nullptr;
        });
        return true;
    }();
    Q_UNUSED(once)
}

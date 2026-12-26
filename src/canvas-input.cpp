// SPDX-FileCopyrightText: 2026 Leven OS contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// Keyboard, mouse, clipboard and composing (dead keys, IME)
#include "canvas.h"
#include <QClipboard>
#include <QCursor>
#include <QGuiApplication>
#include <QInputMethod>
#include <QMimeData>
#include <QStyleHints>
#include <cmath>

using namespace Qt::StringLiterals;

size_t Canvas::len(QStringView t)
{
    size_t n = 0;
    for (qsizetype i = 0; i < t.size(); ++i, ++n)
        if (t[i].isHighSurrogate() && i + 1 < t.size() && t[i + 1].isLowSurrogate())
            ++i;
    return n;
}

// --- Movement

size_t Canvas::leftOf(size_t pos, bool word)
{
    const Spot m = spot(pos);
    if (m.character > 0) {
        const int j = m.piece->arrangement.previousCursorPosition(toUnit(*m.piece, m.character), word ? QTextLayout::SkipWords : QTextLayout::SkipCharacters);
        return m.piece->od + size_t(toChar(*m.piece, j));
    }
    if (m.piece->piece > 0)
        return pos - 1;
    return m.piece->line > 0 ? textEnd(m.piece->line - 1) : 0;
}
size_t Canvas::rightOf(size_t pos, bool word)
{
    const size_t r = d().line_at(pos);
    if (pos >= textEnd(r))
        return r + 1 < d().line_count() ? d().beginning(r + 1) : pos;
    const Spot m = spot(pos);
    const int j = m.piece->arrangement.nextCursorPosition(toUnit(*m.piece, m.character), word ? QTextLayout::SkipWords : QTextLayout::SkipCharacters);
    return std::min(std::max(pos + 1, m.piece->od + size_t(toChar(*m.piece, j))), textEnd(r));
}
size_t Canvas::vertical(size_t pos, int how_many)
{
    const Spot m = spot(pos);
    if (m_targetX < 0)
        m_targetX = cursorX(m);
    PiecePtr k = m.piece;
    int l = textLine(m).lineNumber();
    size_t r = k->line, i = k->piece;
    for (; how_many > 0; --how_many) {
        if (l + 1 < k->arrangement.lineCount()) {
            ++l;
        } else if (followingPiece(r, i)) {
            k = piece(r, i);
            l = 0;
        } else {
            return textEnd(r);
        }
    }
    for (; how_many < 0; ++how_many) {
        if (l > 0) {
            --l;
        } else if (previousPiece(r, i)) {
            k = piece(r, i);
            l = k->arrangement.lineCount() - 1;
        } else {
            return 0;
        }
    }
    return posAt(*k, k->arrangement.lineAt(l), m_targetX);
}
std::pair<size_t, size_t> Canvas::wordAt(size_t pos)
{
    const Spot m = spot(pos);
    const QString &t = m.piece->text;
    if (t.isEmpty())
        return {pos, pos};
    const auto kind = [&](qsizetype i) { return t[i].isLetterOrNumber() || t[i] == u'_' || t[i].isMark() || t[i].isSurrogate() ? 2 : t[i].isSpace() ? 1 : 0; };
    qsizetype a = std::min<qsizetype>(toUnit(*m.piece, m.character), t.size() - 1);
    if (a > 0 && kind(a) != 2 && kind(a - 1) == 2)
        --a;
    const int z = kind(a);
    qsizetype b = a + 1;
    while (a > 0 && kind(a - 1) == z)
        --a;
    while (b < t.size() && kind(b) == z)
        ++b;
    return {m.piece->od + size_t(toChar(*m.piece, int(a))), m.piece->od + size_t(toChar(*m.piece, int(b)))};
}
std::pair<size_t, size_t> Canvas::lineAt(size_t pos) const
{
    const size_t r = d().line_at(pos);
    return {d().beginning(r), r + 1 < d().line_count() ? d().beginning(r + 1) : d().char_count()};
}

void Canvas::go(size_t pos, bool selection, bool keepX)
{
    if (!keepX)
        m_targetX = -1;
    m_card->setCursor(pos, selection ? m_card->anchor() : pos);
    if (selection)
        toSelection();
}
// Puts the selection into the primary selection for middle-click paste
void Canvas::toSelection()
{
    auto *s = QGuiApplication::clipboard();
    if (s->supportsSelection() && m_card->chosenCount() > 0 && m_card->chosenCount() < 1'000'000)
        s->setText(m_card->chosenText(), QClipboard::Selection);
}

// --- Edits

void Canvas::erase(size_t od, size_t end, int kind)
{
    m_targetX = -1;
    if (end > od)
        m_card->modify(od, end - od, {}, kind);
}
void Canvas::textLabel(const QString &t, int kind)
{
    m_targetX = -1;
    const size_t a = m_card->selectionFrom(), b = m_card->selectionEnd();
    // Typing over a selection starts an undo step that next letters join
    m_card->modify(a, b - a, t, kind);
}
void Canvas::eraseSelection()
{
    if (ma())
        erase(m_card->selectionFrom(), m_card->selectionEnd(), 0);
}
void Canvas::copy()
{
    if (ma() && m_card->chosenCount() > 0)
        QGuiApplication::clipboard()->setText(m_card->chosenText());
}
void Canvas::cut()
{
    if (!ma() || !m_card->isEditable())
        return;
    copy();
    eraseSelection();
}
void Canvas::insert()
{
    if (ma() && m_card->isEditable())
        if (const QString t = QGuiApplication::clipboard()->text(); !t.isEmpty())
            textLabel(t, 0);
}

void Canvas::indent(bool more)
{
    const size_t a = m_card->selectionFrom(), b = m_card->selectionEnd();
    const size_t r1 = d().line_at(a);
    size_t r2 = d().line_at(b);
    if (r2 > r1 && b == d().beginning(r2))
        --r2;
    const size_t od = d().beginning(r1), end = d().end(r2);
    const QString original = fromRust(d().text(od, end));
    const size_t cursor = m_card->cursor();
    QStringList lines = original.split(u'\n');
    for (QString &r : lines) {
        if (more) {
            if (!r.isEmpty())
                r.prepend(u'\t');
        } else if (r.startsWith(u'\t')) {
            r.remove(0, 1);
        } else {
            for (int i = 0; i < 4 && r.startsWith(u' '); ++i)
                r.remove(0, 1);
        }
    }
    const QString t = lines.join(u'\n');
    if (t == original)
        return;
    m_card->modify(od, end - od, t);
    if (r1 == r2 && a == b) {
        const size_t o = size_t(std::abs(t.size() - original.size()));
        const size_t k = more ? cursor + o : std::max(od, cursor - std::min(cursor, o));
        return m_card->setCursor(k, k);
    }
    m_card->setCursor(m_card->cursor(), od);
}

// --- Keyboard

bool Canvas::event(QEvent *u)
{
    if (u->type() == QEvent::ShortcutOverride) {
        auto *k = static_cast<QKeyEvent *>(u);
        static const QKeySequence::StandardKey ours[] = {QKeySequence::Undo, QKeySequence::Redo, QKeySequence::Copy, QKeySequence::Cut, QKeySequence::Paste, QKeySequence::SelectAll,
            QKeySequence::DeleteStartOfWord, QKeySequence::DeleteEndOfWord, QKeySequence::MoveToPreviousWord, QKeySequence::MoveToNextWord, QKeySequence::MoveToStartOfDocument, QKeySequence::MoveToEndOfDocument};
        const bool isTyping = !(k->modifiers() & (Qt::ControlModifier | Qt::AltModifier | Qt::MetaModifier)) && !k->text().isEmpty() && k->text()[0].isPrint();
        if (isTyping || std::any_of(std::begin(ours), std::end(ours), [&](auto s) { return k->matches(s); })) {
            u->accept();
            return true;
        }
    }
    return QQuickItem::event(u);
}

void Canvas::keyPressEvent(QKeyEvent *u)
{
    if (!ma()) {
        u->ignore();
        return;
    }
    using K = QKeySequence;
    if (!m_validLength)
        layOut();
    const size_t pos = m_card->cursor();
    const bool selection = m_card->chosenCount() > 0, typingNow = m_card->isEditable();
    const int side = std::max(1, int(height() / m_lineHeight) - 2);
    const auto line = [&] { return d().line_at(pos); };
    // Start and end of the screen line, second press of the whole line
    const auto beginning = [&] {
        const Spot m = spot(pos);
        const QTextLine l = textLine(m);
        const size_t visualPos = m.piece->od + size_t(toChar(*m.piece, l.textStart()));
        if (pos != visualPos && (l.lineNumber() > 0 || m.piece->piece > 0))
            return visualPos;
        const size_t z = d().beginning(line());
        const QString t = fromRust(d().text(z, std::min(d().end(line()), z + 400)));
        qsizetype i = 0;
        while (i < t.size() && (t[i] == u' ' || t[i] == u'\t'))
            ++i;
        return pos == z + size_t(i) ? z : z + size_t(i);
    };
    const auto end = [&] {
        const Spot m = spot(pos);
        const QTextLine l = textLine(m);
        const size_t v = posAt(*m.piece, l, 1e7);
        return pos == v ? textEnd(line()) : v;
    };
    struct { K::StandardKey key_cap, withSelection; std::function<size_t()> destination; bool keepX = false; } const movements[] = {
        {K::MoveToPreviousChar, K::SelectPreviousChar, [&] { return leftOf(pos, false); }},
        {K::MoveToNextChar, K::SelectNextChar, [&] { return rightOf(pos, false); }},
        {K::MoveToPreviousWord, K::SelectPreviousWord, [&] { return leftOf(pos, true); }},
        {K::MoveToNextWord, K::SelectNextWord, [&] { return rightOf(pos, true); }},
        {K::MoveToPreviousLine, K::SelectPreviousLine, [&] { return vertical(pos, -1); }, true},
        {K::MoveToNextLine, K::SelectNextLine, [&] { return vertical(pos, 1); }, true},
        {K::MoveToPreviousPage, K::SelectPreviousPage, [&] { return vertical(pos, -side); }, true},
        {K::MoveToNextPage, K::SelectNextPage, [&] { return vertical(pos, side); }, true},
        {K::MoveToStartOfLine, K::SelectStartOfLine, beginning},
        {K::MoveToEndOfLine, K::SelectEndOfLine, end},
        {K::MoveToStartOfDocument, K::SelectStartOfDocument, [&] { return size_t(0); }},
        {K::MoveToEndOfDocument, K::SelectEndOfDocument, [&] { return d().char_count(); }},
    };
    for (const auto &p : movements) {
        const bool s = u->matches(p.withSelection);
        if (!s && !u->matches(p.key_cap))
            continue;
        if (p.key_cap == K::MoveToPreviousPage || p.key_cap == K::MoveToNextPage)
            shiftBy((p.key_cap == K::MoveToNextPage ? 1 : -1) * side * m_lineHeight);
        if (!s && selection && p.key_cap == K::MoveToPreviousChar)
            go(m_card->selectionFrom(), false);
        else if (!s && selection && p.key_cap == K::MoveToNextChar)
            go(m_card->selectionEnd(), false);
        else
            go(p.destination(), s, p.keepX);
        return;
    }
    if (u->matches(K::Copy))
        return copy();
    if (u->matches(K::SelectAll)) {
        m_card->selectAll();
        return toSelection();
    }
    // Shift+Tab, and Tab in a read-only file, move focus
    if (!typingNow) {
        const bool attempt = !u->text().isEmpty() && u->text()[0].isPrint() && !(u->modifiers() & (Qt::ControlModifier | Qt::AltModifier));
        if (attempt)
            Q_EMIT m_card->tellingChanged();
        u->setAccepted(attempt);
        return;
    }
    if (u->matches(K::Undo))
        return m_card->back();
    if (u->matches(K::Redo) || (u->key() == Qt::Key_Y && u->modifiers() == Qt::ControlModifier))
        return m_card->again();
    if (u->matches(K::Cut))
        return cut();
    if (u->matches(K::Paste))
        return insert();
    if (u->matches(K::DeleteStartOfWord))
        return erase(selection ? m_card->selectionFrom() : leftOf(pos, true), selection ? m_card->selectionEnd() : pos, 0);
    if (u->matches(K::DeleteEndOfWord))
        return erase(selection ? m_card->selectionFrom() : pos, selection ? m_card->selectionEnd() : rightOf(pos, true), 0);
    const bool isPlain = !(u->modifiers() & (Qt::ControlModifier | Qt::AltModifier | Qt::MetaModifier));
    switch (u->key()) {
    case Qt::Key_Backspace:
        if (!isPlain)
            break;
        return selection ? eraseSelection() : erase(leftOf(pos, false), pos, 2);
    case Qt::Key_Delete:
        if (!isPlain)
            break;
        return selection ? eraseSelection() : erase(pos, rightOf(pos, false), 3);
    case Qt::Key_Return: case Qt::Key_Enter: {
        if (!isPlain)
            break;
        const size_t z = d().beginning(d().line_at(m_card->selectionFrom()));
        const QString t = fromRust(d().text(z, std::min(m_card->selectionFrom(), z + 400)));
        qsizetype i = 0;
        while (i < t.size() && (t[i] == u' ' || t[i] == u'\t'))
            ++i;
        return textLabel(u'\n' + t.left(i), 1);
    }
    case Qt::Key_Tab:
        if (!isPlain)
            break;
        return d().line_at(m_card->selectionFrom()) != d().line_at(m_card->selectionEnd()) ? indent(true) : textLabel(u"\t"_s, 1);
    case Qt::Key_Backtab:
        return indent(false);
    default: break;
    }
    // Some layouts report AltGr as Ctrl+Alt
    const auto m = u->modifiers() & (Qt::ControlModifier | Qt::AltModifier | Qt::MetaModifier);
    if (!u->text().isEmpty() && (u->text()[0].isPrint() || u->text()[0].isSurrogate()) && (m == Qt::NoModifier || m == (Qt::ControlModifier | Qt::AltModifier)))
        return textLabel(u->text(), 1);
    u->ignore();
}

// --- Composing

void Canvas::silence()
{
    if (m_draftText.isEmpty())
        return;
    m_draftText.clear();
    m_draftFormats.clear();
    m_draftCursor = 0;
    if (hasActiveFocus())
        QGuiApplication::inputMethod()->reset();
}

void Canvas::inputMethodEvent(QInputMethodEvent *u)
{
    if (!ma() || !m_card->isEditable()) {
        u->ignore();
        return;
    }
    const bool hadDraft = !m_draftText.isEmpty();
    m_draftText.clear();
    m_draftFormats.clear();
    m_draftCursor = 0;
    if (!u->commitString().isEmpty() || u->replacementLength() > 0) {
        if (u->replacementLength() > 0) {
            const Spot m = spot(m_card->cursor());
            const int j = toUnit(*m.piece, m.character) + u->replacementStart();
            const size_t a = m.piece->od + size_t(toChar(*m.piece, std::max(0, j))), b = m.piece->od + size_t(toChar(*m.piece, std::max(0, j + u->replacementLength())));
            m_card->modify(a, b - a, u->commitString());
        } else {
            textLabel(u->commitString(), 1);
        }
    } else if (!u->preeditString().isEmpty() && m_card->chosenCount() > 0) {
        eraseSelection();
    }
    if (!u->preeditString().isEmpty()) {
        m_draftText = u->preeditString();
        m_draftCursor = int(m_draftText.size());
        for (const auto &a : u->attributes()) {
            if (a.type == QInputMethodEvent::Cursor)
                m_draftCursor = a.length ? a.start : -1;
            else if (a.type == QInputMethodEvent::TextFormat)
                m_draftFormats.append({a.start, a.length, qvariant_cast<QTextFormat>(a.value).toCharFormat()});
        }
        if (m_draftFormats.isEmpty()) {
            QTextCharFormat f;
            f.setFontUnderline(true);
            m_draftFormats.append({0, int(m_draftText.size()), f});
        }
    }
    if (hadDraft || !m_draftText.isEmpty()) {
        discard(d().line_at(m_card->cursor()));
        // Line 0 clears everything, otherwise only from the cursor down
        m_shouldReveal = true;
    }
    startBlinking();
    updateInputMethod(Qt::ImQueryInput);
    u->accept();
}

QVariant Canvas::inputMethodQuery(Qt::InputMethodQuery query) const
{
    auto *ja = const_cast<Canvas *>(this);
    if (query == Qt::ImEnabled)
        return bool(flags() & ItemAcceptsInputMethod) && ma() && m_card->isEditable();
    if (!ma())
        return QQuickItem::inputMethodQuery(query);
    const auto surroundings = [&] { return ja->spot(m_card->cursor()); };
    switch (query) {
    case Qt::ImCursorRectangle: return ja->charRectangle(m_card->cursor());
    case Qt::ImAnchorRectangle: return ja->charRectangle(m_card->anchor());
    case Qt::ImFont: return m_textFont;
    case Qt::ImSurroundingText: return surroundings().piece->text;
    case Qt::ImCursorPosition: { const auto m = surroundings(); return toUnit(*m.piece, m.character); }
    case Qt::ImAnchorPosition: {
        const auto m = surroundings();
        const auto a = std::clamp(m_card->anchor(), m.piece->od, m.piece->od + size_t(m.piece->char_count));
        return toUnit(*m.piece, int(a - m.piece->od));
    }
    case Qt::ImTextBeforeCursor: { const auto m = surroundings(); return m.piece->text.left(toUnit(*m.piece, m.character)); }
    case Qt::ImTextAfterCursor: { const auto m = surroundings(); return m.piece->text.mid(toUnit(*m.piece, m.character)); }
    case Qt::ImCurrentSelection: return m_card->chosenCount() < 4000 ? m_card->chosenText() : QString();
    case Qt::ImReadOnly: return !m_card->isEditable();
    case Qt::ImHints: return int(Qt::ImhMultiLine | Qt::ImhNoPredictiveText);
    default: return QQuickItem::inputMethodQuery(query);
    }
}

void Canvas::focusInEvent(QFocusEvent *u)
{
    QQuickItem::focusInEvent(u);
    startBlinking();
}
void Canvas::focusOutEvent(QFocusEvent *u)
{
    if (!m_draftText.isEmpty()) {
        silence();
        discard();
    }
    QQuickItem::focusOutEvent(u);
    startBlinking();
}

// --- Mouse

void Canvas::mousePressEvent(QMouseEvent *u)
{
    forceActiveFocus(Qt::MouseFocusReason);
    if (!ma())
        return;
    if (!m_draftText.isEmpty()) {
        QGuiApplication::inputMethod()->commit();
    }
    const size_t pos = posAtPoint(u->position());
    if (u->button() == Qt::RightButton) {
        if (pos < m_card->selectionFrom() || pos > m_card->selectionEnd())
            go(pos, false);
        Q_EMIT rightClick(u->position().x(), u->position().y());
        return;
    }
    if (u->button() == Qt::MiddleButton) {
        if (auto *s = QGuiApplication::clipboard(); s->supportsSelection() && m_card->isEditable()) {
            const QString t = s->text(QClipboard::Selection);
            go(pos, false);
            textLabel(t, 0);
        }
        return;
    }
    m_targetX = -1;
    m_pt = u->position();
    m_dragging = true;
    const bool number = m_numbersShown && u->position().x() < toLeft() - m_margin / 2;
    if (number || (m_sinceDoubleClick.isValid() && m_sinceDoubleClick.elapsed() < QGuiApplication::styleHints()->mouseDoubleClickInterval())) {
        // Triple click or click on a line number: whole line
        m_sinceDoubleClick.invalidate();
        m_granularity = 2;
        m_defaults = lineAt(pos);
        m_card->setCursor(m_defaults.second, m_defaults.first, false);
        return toSelection();
    }
    m_granularity = 0;
    m_defaults = {pos, pos};
    if (u->modifiers() & Qt::ShiftModifier) {
        m_defaults = {m_card->anchor(), m_card->anchor()};
        return go(pos, true);
    }
    m_card->setCursor(pos, pos, false);
}
void Canvas::mouseDoubleClickEvent(QMouseEvent *u)
{
    if (!ma() || u->button() != Qt::LeftButton)
        return;
    m_dragging = true;
    m_granularity = 1;
    m_defaults = wordAt(posAtPoint(u->position()));
    m_card->setCursor(m_defaults.second, m_defaults.first, false);
    m_sinceDoubleClick.start();
    toSelection();
}
void Canvas::drag(QPointF pt)
{
    if (!ma() || !m_dragging)
        return;
    // Past the window edge the text autoscrolls, faster the farther
    const qreal za = pt.y() < 0 ? pt.y() : pt.y() > height() ? pt.y() - height() : 0;
    if (za != 0) {
        shiftBy(std::clamp(za, -200.0, 200.0) / 3 + (za > 0 ? 2 : -2));
        layOut();
        pt.setY(std::clamp(pt.y(), 0.0, height() - 1));
    }
    if (za != 0 && !m_edgeDrag.isActive())
        m_edgeDrag.start();
    else if (za == 0)
        m_edgeDrag.stop();
    const size_t pos = posAtPoint(pt);
    const auto z = m_granularity == 1 ? wordAt(pos) : m_granularity == 2 ? lineAt(pos) : std::pair(pos, pos);
    if (z.first < m_defaults.first)
        m_card->setCursor(z.first, m_defaults.second, za == 0 && !m_wrapLines);
    else
        m_card->setCursor(std::max(z.second, m_defaults.second), m_defaults.first, za == 0 && !m_wrapLines);
}
void Canvas::mouseMoveEvent(QMouseEvent *u)
{
    if (!m_dragging)
        return;
    if (m_granularity == 0 && !m_edgeDrag.isActive() && (u->position() - m_pt).manhattanLength() < QGuiApplication::styleHints()->startDragDistance() / 3)
        return;
    m_pt = u->position();
    drag(m_pt);
}
void Canvas::mouseReleaseEvent(QMouseEvent *u)
{
    if (u->button() != Qt::LeftButton)
        return;
    m_edgeDrag.stop();
    if (std::exchange(m_dragging, false) && ma())
        toSelection();
}
void Canvas::hoverMoveEvent(QHoverEvent *u)
{
    setCursor(m_numbersShown && u->position().x() < toLeft() - m_margin / 2 ? Qt::ArrowCursor : Qt::IBeamCursor);
}
void Canvas::wheelEvent(QWheelEvent *u)
{
    if (u->modifiers() & Qt::ControlModifier) {
        if (u->angleDelta().y() != 0)
            Q_EMIT zoom_in(u->angleDelta().y() > 0 ? 1 : -1);
        return;
    }
    if (!ma())
        return;
    QPointF o = u->hasPixelDelta() ? QPointF(u->pixelDelta()) : QPointF(u->angleDelta()) / 120 * QGuiApplication::styleHints()->wheelScrollLines() * m_lineHeight;
    if (u->modifiers() & Qt::ShiftModifier)
        o = {o.y() + o.x(), 0};
    if (o.x() != 0 && !m_wrapLines)
        toOffsetX(m_x - o.x());
    if (o.y() != 0)
        shiftBy(-o.y());
}

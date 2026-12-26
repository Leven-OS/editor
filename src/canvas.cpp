// SPDX-FileCopyrightText: 2026 Leven OS contributors
// SPDX-License-Identifier: GPL-3.0-or-later
#include "canvas.h"
#include <QFontDatabase>
#include <QFontMetricsF>
#include <QGuiApplication>
#include <QQuickWindow>
#include <QSGRectangleNode>
#include <QSGTextNode>
#include <QStyleHints>
#include <cmath>

void turnOnAccessibility();

Canvas::Canvas(QQuickItem *parent) : QQuickItem(parent)
{
    turnOnAccessibility();
    setFlags(ItemHasContents | ItemAcceptsInputMethod);
    setAcceptedMouseButtons(Qt::LeftButton | Qt::RightButton | Qt::MiddleButton);
    setAcceptHoverEvents(true);
    connect(this, &Canvas::designChanged, this, &Canvas::changeDesign);
    connect(&m_blinkTimer, &QTimer::timeout, this, [this] {
        // After a while the cursor stays lit, so an idle window does not wake the CPU
        m_cursorLit = ++m_blinkCount > 20 || !m_cursorLit;
        if (m_blinkCount > 20)
            m_blinkTimer.stop();
        update();
    });
    m_edgeDrag.setInterval(30);
    connect(&m_edgeDrag, &QTimer::timeout, this, [this] { drag(m_pt); });
    m_coloring.setInterval(0);
    connect(&m_coloring, &QTimer::timeout, this, [this] {
        if (!ma()) {
            m_coloring.stop();
            return;
        }
        if (d().finish_coloring(m_shown.empty() ? 0 : m_shown.back().piece->line, 3000)) {
            m_coloring.stop();
            discard();
        }
    });
    changeDesign();
}
Canvas::~Canvas() = default;

void Canvas::setTab(Card *k)
{
    if (k == m_card)
        return;
    if (m_card)
        m_card->disconnect(this);
    silence();
    m_card = k;
    m_dragging = false;
    m_x = 0;
    m_widest = 0;
    if (k) {
        m_top = k->top;
        connect(k, &Card::textChanged, this, [this](qulonglong od) { m_widest = od == 0 ? 0 : m_widest; discard(od); });
        connect(k, &Card::cursorChanged, this, [this](bool shouldReveal) {
            m_shouldReveal |= shouldReveal;
            startBlinking();
            redraw();
            updateInputMethod(Qt::ImQueryInput);
        });
        connect(k, &Card::matchesChanged, this, &QQuickItem::update);
        connect(k, &Card::statusChanged, this, [this] { m_top = m_card->top; discard(); });
    }
    discard();
    startBlinking();
    updateInputMethod();
    Q_EMIT tabChanged();
}

// --- Appearance

void Canvas::changeDesign()
{
    m_textFont = m_monospace ? QFontDatabase::systemFont(QFontDatabase::FixedFont) : QGuiApplication::font();
    m_textFont.setPixelSize(m_extent);
    if (!m_monospace)
        m_textFont.setWeight(QFont::Weight(m_textWeight));
    const QFontMetricsF m(m_textFont);
    m_lineHeight = std::ceil(m.height() * (m_monospace ? 1.3 : 1.35));
    m_charWidth = m.averageCharWidth();
    QFont c = QGuiApplication::font();
    c.setPixelSize(std::max(10, m_extent - 2));
    m_digitWidth = QFontMetricsF(c).horizontalAdvance(QLatin1Char('0'));
    m_widest = 0;
    if (m_wrapLines)
        m_x = 0;
    discard();
}

static QColor mixColors(const QColor &a, const QColor &b, qreal howMuchB)
{
    return QColor::fromRgbF(float(a.redF() * (1 - howMuchB) + b.redF() * howMuchB), float(a.greenF() * (1 - howMuchB) + b.greenF() * howMuchB), float(a.blueF() * (1 - howMuchB) + b.blueF() * howMuchB));
}

QTextCharFormat Canvas::format(core::Kind kind) const
{
    using D = core::Kind;
    QTextCharFormat f;
    const auto makeBold = [&] { f.setFontWeight(m_monospace ? QFont::Bold : m_emphasisWeight); };
    QColor b = tint("text");
    switch (kind) {
    case D::Comment: b = mixColors(tint("muted"), tint("backdrop"), 0.32); break;
    case D::Key: case D::Marker: b = tint("accent"); break;
    case D::StringValue: case D::Code: b = tint("warning"); break;
    case D::Number: b = mixColors(tint("error"), tint("text"), 0.15); break;
    case D::Word: b = tint("accent"); makeBold(); break;
    case D::Headline: b = tint("accent"); makeBold(); break;
    case D::Emphasis: makeBold(); break;
    case D::Italic: f.setFontItalic(true); break;
    case D::LinkItem: b = tint("accent"); f.setFontUnderline(true); break;
    default: break;
    }
    f.setForeground(b);
    return f;
}

qreal Canvas::toLeft() const
{
    if (!m_numbersShown || !ma())
        return m_margin;
    const int digitPlaces = std::max(3, int(QString::number(d().line_count()).size()));
    return std::ceil(m_margin * 1.75 + digitPlaces * m_digitWidth);
}

// --- Layout

size_t Canvas::pieceCount(size_t line) const
{
    const size_t n = d().end(line) - d().beginning(line);
    return n == 0 ? 1 : (n + PieceLength - 1) / PieceLength;
}
bool Canvas::followingPiece(size_t &line, size_t &i) const
{
    if (i + 1 < pieceCount(line))
        return ++i, true;
    if (line + 1 >= d().line_count())
        return false;
    ++line;
    i = 0;
    return true;
}
bool Canvas::previousPiece(size_t &line, size_t &i) const
{
    if (i > 0)
        return --i, true;
    if (line == 0)
        return false;
    i = pieceCount(--line) - 1;
    return true;
}

Canvas::PiecePtr Canvas::piece(size_t line, size_t i)
{
    const quint64 key = quint64(line) << 20 | i;
    if (const auto n = m_pieces.find(key); n != m_pieces.end())
        return n->second;
    auto k = std::make_shared<Piece>();
    k->number = m_following++;
    k->line = line;
    k->piece = i;
    k->od = d().beginning(line) + i * PieceLength;
    const size_t end = std::min(d().end(line), k->od + PieceLength);
    k->char_count = int(end - k->od);
    k->text = fromRust(d().text(k->od, end));
    // Show control characters, except \r of mixed endings; character count is unchanged
    for (QChar &z : k->text)
        if (z.unicode() < 0x20 && z != u'\t')
            z = z == u'\r' ? QChar(0x200B) : QChar(0x2400 + z.unicode());

    QTextLayout &l = k->arrangement;
    l.setText(k->text);
    l.setFont(m_textFont);
    l.setCacheEnabled(true);
    QTextOption o;
    o.setWrapMode(m_wrapLines ? QTextOption::WrapAtWordBoundaryOrAnywhere : QTextOption::NoWrap);
    o.setTabStopDistance(m_charWidth * (m_monospace ? 4 : 5));
    l.setTextOption(o);
    QList<QTextLayout::FormatRange> formats;
    if (i == 0)
        for (const auto &u : d().segments(line))
            formats.append({u.od, u.len, format(u.kind)});
    const auto kde = m_card->cursor();
    if (!m_draftText.isEmpty() && kde >= k->od && (kde < end || (kde == end && end == d().end(line)))) {
        const int j = toUnit(*k, int(kde - k->od));
        l.setPreeditArea(j, m_draftText);
        for (auto &f : formats) {
            if (f.start >= j)
                f.start += int(m_draftText.size());
            else if (f.start + f.length > j)
                f.length += int(m_draftText.size());
        }
        for (auto f : std::as_const(m_draftFormats)) {
            f.start += j;
            formats.append(f);
        }
    }
    l.setFormats(formats);
    const qreal breadth = m_wrapLines ? std::max(60.0, width() - toLeft() - m_margin - 4) : 1e6;
    k->onTop = line == 0 && i == 0 ? m_margin / 2 : 0;
    qreal y = 0;
    l.beginLayout();
    for (QTextLine r = l.createLine(); r.isValid(); r = l.createLine()) {
        r.setLineWidth(breadth);
        const qreal v = std::max(m_lineHeight, std::ceil(r.height()));
        r.setPosition({0, y + std::floor((v - r.height()) / 2)});
        y += v;
        k->breadth = std::max(k->breadth, r.naturalTextWidth());
    }
    l.endLayout();
    k->tallness = k->onTop + y + (end == d().char_count() ? m_margin / 2 : 0);
    m_pieces.emplace(key, k);
    return k;
}

void Canvas::discard(size_t fromLine)
{
    if (fromLine == size_t(-1))
        return;
    if (fromLine == 0)
        m_pieces.clear();
    else
        std::erase_if(m_pieces, [&](const auto &k) { return k.second->line >= fromLine; });
    m_newNodes |= fromLine == 0;
    redraw();
}
void Canvas::redraw()
{
    m_validLength = false;
    polish();
    update();
}

void Canvas::updatePolish()
{
    if (!m_validLength)
        layOut();
}

// Estimated text height before a position, good enough for the scrollbar
qreal Canvas::measure(size_t line, size_t pos) const
{
    if (!m_wrapLines)
        return m_lineHeight * (qreal(line) + qreal(pos) / PieceLength);
    const qreal perLine = std::max(10.0, (width() - toLeft() - m_margin) / m_charWidth);
    return m_lineHeight * (qreal(line) * 0.6 + qreal(pos) / perLine);
}

void Canvas::layOut()
{
    m_validLength = true;
    m_shown.clear();
    if (!ma() || width() <= 0 || height() <= 0) {
        Q_EMIT offsetChanged();
        return;
    }
    // Colors need state from previous lines; a far jump computes it gradually
    if (!d().finish_coloring(m_top.line + size_t(height() / m_lineHeight) + 2, 4000) && !m_coloring.isActive())
        m_coloring.start();
    m_top.line = std::min(m_top.line, d().line_count() - 1);
    m_top.piece = std::min(m_top.piece, pieceCount(m_top.line) - 1);
    m_top.dy = std::min(m_top.dy, piece(m_top.line, m_top.piece)->tallness - 1);
    if (std::exchange(m_shouldReveal, false))
        revealCursor();
    alignEnd();

    size_t r = m_top.line, i = m_top.piece;
    qreal y = -m_top.dy;
    do {
        auto k = piece(r, i);
        m_shown.push_back({k, y});
        y += k->tallness;
        m_widest = std::max(m_widest, k->breadth);
    } while (y < height() && followingPiece(r, i));

    if (m_pieces.size() > 400) {
        const auto a = m_shown.front().piece->line, b = m_shown.back().piece->line;
        std::erase_if(m_pieces, [&](const auto &k) { return k.second->line < a || k.second->line > b; });
    }
    m_card->top = m_top;

    const ScrollPos n = lowestTop();
    const auto kde = [&](const ScrollPos &v) {
        const auto k = piece(v.line, v.piece);
        const qreal a = measure(v.line, k->od), b = measure(v.line + (v.piece + 1 == pieceCount(v.line)), k->od + size_t(k->char_count));
        return a + (b - a) * v.dy / k->tallness;
    };
    const qreal goal = kde(n);
    m_total = goal > 0 ? goal + height() : height();
    m_offset = goal > 0 ? std::min(1.0, kde(m_top) / goal) * (m_total - height()) : 0;
    Q_EMIT offsetChanged();
}

ScrollPos Canvas::lowestTop()
{
    ScrollPos v{d().line_count() - 1, 0, 0};
    v.piece = pieceCount(v.line) - 1;
    qreal remaining = height();
    for (;;) {
        const qreal h = piece(v.line, v.piece)->tallness;
        if (h >= remaining) {
            v.dy = h - remaining;
            return v;
        }
        remaining -= h;
        if (!previousPiece(v.line, v.piece))
            return {0, 0, 0};
    }
}
static bool isLower(const ScrollPos &a, const ScrollPos &b)
{
    return std::tie(a.line, a.piece, a.dy) > std::tie(b.line, b.piece, b.dy);
}
void Canvas::alignEnd()
{
    if (const ScrollPos n = lowestTop(); isLower(m_top, n))
        m_top = n;
}

void Canvas::shiftBy(qreal dy)
{
    if (!ma())
        return;
    m_top.dy += std::round(dy);
    while (m_top.dy < 0) {
        if (!previousPiece(m_top.line, m_top.piece)) {
            m_top.dy = 0;
            break;
        }
        m_top.dy += piece(m_top.line, m_top.piece)->tallness;
    }
    for (qreal h; m_top.dy >= (h = piece(m_top.line, m_top.piece)->tallness);) {
        if (!followingPiece(m_top.line, m_top.piece)) {
            m_top.dy = h - 1;
            break;
        }
        m_top.dy -= h;
    }
    redraw();
}

void Canvas::toOffset(qreal p)
{
    if (!ma() || m_total <= height())
        return;
    const ScrollPos n = lowestTop();
    const auto kn = piece(n.line, n.piece);
    const qreal goal = measure(n.line, kn->od + size_t(kn->char_count * n.dy / kn->tallness)) * std::clamp(p / (m_total - height()), 0.0, 1.0);
    size_t a = 0, b = d().char_count();
    while (a < b) {
        const size_t s = (a + b + 1) / 2;
        if (measure(d().line_at(s), s) <= goal)
            a = s;
        else
            b = s - 1;
    }
    const size_t r = d().line_at(a);
    m_top = {r, std::min((a - d().beginning(r)) / PieceLength, pieceCount(r) - 1), 0};
    const auto k = piece(m_top.line, m_top.piece);
    const qreal od = measure(r, k->od), po = measure(r + (m_top.piece + 1 == pieceCount(r)), k->od + size_t(k->char_count));
    m_top.dy = std::floor(std::clamp((goal - od) / std::max(1e-6, po - od), 0.0, 0.999) * k->tallness);
    if (p >= m_total - height() - 0.5)
        m_top = n;
    redraw();
}
void Canvas::toOffsetX(qreal x)
{
    m_x = std::round(std::clamp(x, 0.0, std::max(0.0, totalX() - winX())));
    redraw();
}

void Canvas::revealCursor()
{
    const Spot m = spot(m_card->cursor());
    const QTextLine l = textLine(m);
    const int c = l.lineNumber();
    qreal above = m.piece->onTop;
    for (int i = 0; i < c; ++i)
        above += std::max(m_lineHeight, std::ceil(m.piece->arrangement.lineAt(i).height()));
    const qreal v = std::max(m_lineHeight, std::ceil(l.height()));
    if (c == 0)
        above -= m.piece->onTop;

    const ScrollPos goal{m.piece->line, m.piece->piece, above};
    qreal y = -m_top.dy;
    bool found = false;
    size_t r = m_top.line, i = m_top.piece;
    if (!isLower(m_top, goal)) {
        while (y < height() + 3 * m_lineHeight) {
            if (r == goal.line && i == goal.piece) {
                found = true;
                y += above;
                break;
            }
            y += piece(r, i)->tallness;
            if (!followingPiece(r, i))
                break;
        }
    } else {
        y = 0;
        r = m_top.line;
        i = m_top.piece;
        for (qreal up = m_top.dy;;) {
            if (r == goal.line && i == goal.piece) {
                found = true;
                y = above - up;
                break;
            }
            if (up > 3 * m_lineHeight + m_top.dy || !previousPiece(r, i))
                break;
            up += piece(r, i)->tallness;
        }
    }
    const qreal below = height() - v - m_margin / 2;
    if (found && y < height() + 3 * m_lineHeight && y > -4 * m_lineHeight) {
        if (y < 0)
            m_top = goal;
        else if (y > below) {
            m_top = goal;
            shiftBy(-std::max(0.0, below));
        }
    } else {
        m_top = goal;
        shiftBy(-std::floor(height() / 3));
    }
    m_validLength = true;
    if (!m_wrapLines) {
        const qreal x = cursorX(m), w = winX();
        m_widest = std::max(m_widest, m.piece->breadth);
        if (x - m_x < 0)
            m_x = std::max(0.0, std::floor(x - w / 4));
        else if (x - m_x > w - 2 * m_margin)
            m_x = std::ceil(x - w + w / 4);
        if (x < w - 2 * m_margin && m_x < w / 4)
            m_x = 0;
    }
}

// --- Positions

int Canvas::toUnit(const Piece &k, int character) const
{
    if (k.text.size() == k.char_count)
        return character;
    int j = 0;
    for (int i = 0; i < character && j < k.text.size(); ++i)
        j += k.text[j].isHighSurrogate() ? 2 : 1;
    return j;
}
int Canvas::toChar(const Piece &k, int unit) const
{
    if (k.text.size() == k.char_count)
        return unit;
    int n = 0;
    for (int j = 0; j < unit && j < k.text.size(); ++n)
        j += k.text[j].isHighSurrogate() ? 2 : 1;
    return n;
}
Canvas::Spot Canvas::spot(size_t pos)
{
    pos = std::min(pos, d().char_count());
    const size_t r = d().line_at(pos), v = pos - d().beginning(r);
    const size_t i = std::min(v / PieceLength, pieceCount(r) - 1);
    return {piece(r, i), int(v - i * PieceLength)};
}
QTextLine Canvas::textLine(const Spot &m) const
{
    const int j = toUnit(*m.piece, m.character) + (m_draftText.isEmpty() ? 0 : m_draftCursor);
    const auto l = m.piece->arrangement.lineForTextPosition(j);
    return l.isValid() ? l : m.piece->arrangement.lineAt(m.piece->arrangement.lineCount() - 1);
}
qreal Canvas::cursorX(const Spot &m) const
{
    return textLine(m).cursorToX(toUnit(*m.piece, m.character) + (m_draftText.isEmpty() ? 0 : m_draftCursor));
}
size_t Canvas::posAt(const Piece &k, const QTextLine &l, qreal x) const
{
    int j = l.xToCursor(x);
    // Past the end of a wrapped line the cursor would jump to the next one
    if (l.lineNumber() + 1 < k.arrangement.lineCount() && j >= l.textStart() + l.textLength())
        j = k.arrangement.previousCursorPosition(l.textStart() + l.textLength());
    return std::min(k.od + size_t(toChar(k, j)), textEnd(k.line));
}
// \r before the line end (mixed endings) is invisible, the cursor must not pass it
size_t Canvas::textEnd(size_t line) const
{
    const size_t a = d().beginning(line), b = d().end(line);
    if (b > a && m_card->line_endings() == int(core::LineEndings::Mixed) && fromRust(d().text(b - 1, b)) == QLatin1String("\r"))
        return b - 1;
    return b;
}

size_t Canvas::posAtPoint(QPointF pt)
{
    if (!ma())
        return 0;
    if (!m_validLength || m_shown.empty())
        layOut();
    if (m_shown.empty())
        return 0;
    const Shown *v = &m_shown.front();
    for (const auto &k : m_shown)
        if (pt.y() >= k.y)
            v = &k;
    const auto &l = v->piece->arrangement;
    qreal y = v->y + v->piece->onTop;
    int i = 0;
    for (; i + 1 < l.lineCount(); ++i) {
        y += std::max(m_lineHeight, std::ceil(l.lineAt(i).height()));
        if (pt.y() < y)
            break;
    }
    return posAt(*v->piece, l.lineAt(i), pt.x() - toLeft() + m_x);
}

QRectF Canvas::charRectangle(size_t pos)
{
    if (!ma())
        return {};
    if (!m_validLength)
        layOut();
    const Spot m = spot(pos);
    for (const auto &v : m_shown) {
        if (v.piece->number != m.piece->number)
            continue;
        const QTextLine l = textLine(m);
        return {toLeft() - m_x + cursorX(m), v.y + v.piece->onTop + l.y(), 1, l.height()};
    }
    return {0, -1000, 1, m_lineHeight};
}
QPointF Canvas::cursorSpot()
{
    const QRectF r = charRectangle(m_card ? m_card->cursor() : 0);
    return {std::clamp(r.x(), 0.0, width()), std::clamp(r.bottom(), 0.0, height())};
}

// --- Painting

namespace {
struct Nodes : QSGNode {
    QSGNode *pod = new QSGNode, *texts = new QSGNode, *above = new QSGNode;
    QSGRectangleNode *cursor = nullptr;
    QHash<quint64, QSGTransformNode *> pieces;
    Nodes() { appendChildNode(pod); appendChildNode(texts); appendChildNode(above); }
};
void emptyOut(QSGNode *n)
{
    while (QSGNode *c = n->firstChild()) {
        n->removeChildNode(c);
        delete c;
    }
}
}

QSGNode *Canvas::updatePaintNode(QSGNode *old, UpdatePaintNodeData *)
{
    auto *u = static_cast<Nodes *>(old);
    if (!u)
        u = new Nodes;
    if (std::exchange(m_newNodes, false)) {
        emptyOut(u->texts);
        u->pieces.clear();
    }
    emptyOut(u->pod);
    emptyOut(u->above);
    if (!ma() || m_shown.empty()) {
        emptyOut(u->texts);
        u->pieces.clear();
        return u;
    }
    const auto rectangle = [&](QSGNode *destination, const QRectF &r, const QColor &b) {
        auto *n = window()->createRectangleNode();
        n->setRect(r);
        n->setColor(b);
        destination->appendChildNode(n);
    };
    const qreal x0 = toLeft() - m_x;
    const auto a = m_card->selectionFrom(), b = m_card->selectionEnd();
    QColor selection = tint("selection"), found_match = tint("warning");
    selection.setAlphaF(hasActiveFocus() ? 0.55f : 0.35f);
    found_match.setAlphaF(0.28f);

    QSet<quint64> needed;
    for (const auto &[k, y] : m_shown) {
        const qreal topY = y + k->onTop;
        const auto highlight = [&](size_t od, size_t end, const QColor &backdropColor, bool entire) {
            const auto &l = k->arrangement;
            const int p = toUnit(*k, int(std::max(od, k->od) - k->od)), q = toUnit(*k, int(std::min(end, k->od + size_t(k->char_count)) - k->od));
            qreal ry = topY;
            for (int i = 0; i < l.lineCount(); ++i) {
                const QTextLine r = l.lineAt(i);
                const qreal v = std::max(m_lineHeight, std::ceil(r.height()));
                const int s = r.textStart(), e = s + r.textLength();
                const bool latest = i + 1 == l.lineCount();
                // A selected line ending shows as a small stub past the text
                const bool withEnd = entire && latest && od <= k->od + size_t(k->char_count) && end > k->od + size_t(k->char_count);
                if ((p < e && q > s) || withEnd) {
                    const qreal x1 = p <= s ? 0 : p >= e ? r.naturalTextWidth() : r.cursorToX(p);
                    qreal x2 = q >= e ? std::max(r.naturalTextWidth(), x1) : r.cursorToX(q);
                    if (withEnd)
                        x2 += m_charWidth * 0.6;
                    rectangle(u->pod, QRectF(x0 + std::min(x1, x2), ry, std::abs(x2 - x1), v), backdropColor);
                }
                ry += v;
            }
        };
        if (m_card->match_count() > 0)
            for (const auto &n : d().matches_in(k->od, k->od + size_t(k->char_count)))
                if (n.od != a || n.end != b)
                    highlight(n.od, n.end, found_match, false);
        if (a != b && a <= k->od + size_t(k->char_count) && b >= k->od)
            highlight(a, b, selection, true);

        needed.insert(k->number);
        auto *&t = u->pieces[k->number];
        if (!t) {
            t = new QSGTransformNode;
            auto *n = window()->createTextNode();
            n->setColor(tint("text"));
            n->setRenderType(QSGTextNode::NativeRendering);
            n->addTextLayout(QPointF(0, 0), &k->arrangement);
            t->appendChildNode(n);
            u->texts->appendChildNode(t);
        }
        QMatrix4x4 m;
        m.translate(float(x0), float(topY));
        if (t->matrix() != m)
            t->setMatrix(m);
    }
    for (auto i = u->pieces.begin(); i != u->pieces.end();) {
        if (needed.contains(i.key())) {
            ++i;
            continue;
        }
        u->texts->removeChildNode(i.value());
        delete i.value();
        i = u->pieces.erase(i);
    }

    if (m_numbersShown) {
        const qreal w = toLeft() - m_margin / 2;
        if (m_x > 0)
            rectangle(u->above, QRectF(0, 0, w, height()), tint("backdrop"));
        QFont f = QGuiApplication::font();
        f.setPixelSize(std::max(10, m_extent - 2));
        f.setFeature("tnum", 1);
        auto *n = window()->createTextNode();
        n->setRenderType(QSGTextNode::NativeRendering);
        const size_t here = d().line_at(m_card->cursor());
        const QColor muted = mixColors(tint("muted"), tint("backdrop"), 0.4);
        for (const auto &[k, y] : m_shown) {
            if (k->piece != 0)
                continue;
            QTextLayout l(QString::number(k->line + 1), f);
            l.beginLayout();
            QTextLine r = l.createLine();
            r.setLineWidth(1000);
            l.endLayout();
            const QTextLine first = k->arrangement.lineAt(0);
            n->setColor(k->line == here ? tint("text") : muted);
            n->addTextLayout(QPointF(std::round(w - m_margin / 4 - r.naturalTextWidth()), std::round(y + k->onTop + first.y() + first.ascent() - r.ascent())), &l);
        }
        u->above->appendChildNode(n);
    }
    if (hasActiveFocus() && m_cursorLit && m_card->isEditable() && !(m_draftCursor < 0)) {
        const QRectF r = charRectangle(m_card->cursor());
        if (r.x() >= toLeft() - 1)
            rectangle(u->above, QRectF(std::round(r.x()), r.y(), 2, r.height()), tint("accent"));
    }
    return u;
}

void Canvas::startBlinking()
{
    m_cursorLit = true;
    m_blinkCount = 0;
    const int duration = QGuiApplication::styleHints()->cursorFlashTime();
    if (hasActiveFocus() && duration > 0)
        m_blinkTimer.start(duration / 2);
    else
        m_blinkTimer.stop();
    update();
}

void Canvas::geometryChange(const QRectF &freshOne, const QRectF &former)
{
    QQuickItem::geometryChange(freshOne, former);
    if (freshOne.width() != former.width() && m_wrapLines)
        discard();
    else
        redraw();
}
void Canvas::itemChange(ItemChange z, const ItemChangeData &data)
{
    if (z == ItemDevicePixelRatioHasChanged)
        discard();
    QQuickItem::itemChange(z, data);
}

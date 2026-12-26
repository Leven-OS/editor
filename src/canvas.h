// SPDX-FileCopyrightText: 2026 Leven OS contributors
// SPDX-License-Identifier: GPL-3.0-or-later
#pragma once
#include "card.h"
#include <QElapsedTimer>
#include <QPointer>
#include <QQuickItem>
#include <QTextLayout>
#include <unordered_map>

// Draws and edits tab text, laying out only what is visible; long lines in DelkaKusu chunks
class Canvas : public QQuickItem
{
    Q_OBJECT
    Q_PROPERTY(Card *card READ card WRITE setTab NOTIFY tabChanged)
    Q_PROPERTY(bool wrapLines MEMBER m_wrapLines NOTIFY designChanged)
    Q_PROPERTY(bool lineNumbers MEMBER m_numbersShown NOTIFY designChanged)
    Q_PROPERTY(bool monospace MEMBER m_monospace NOTIFY designChanged)
    Q_PROPERTY(int extent MEMBER m_extent NOTIFY designChanged)
    Q_PROPERTY(int weightStrong MEMBER m_emphasisWeight NOTIFY designChanged)
    Q_PROPERTY(int weightText MEMBER m_textWeight NOTIFY designChanged)
    Q_PROPERTY(int margin MEMBER m_margin NOTIFY designChanged)
    Q_PROPERTY(QVariantMap colors MEMBER m_colors NOTIFY designChanged)
    // Scrollbar estimate, exact wrapped heights of a whole file would take seconds
    Q_PROPERTY(qreal offset READ offset NOTIFY offsetChanged)
    Q_PROPERTY(qreal total READ total NOTIFY offsetChanged)
    Q_PROPERTY(qreal offsetX READ offsetX NOTIFY offsetChanged)
    Q_PROPERTY(qreal totalX READ totalX NOTIFY offsetChanged)
    Q_PROPERTY(qreal winX READ winX NOTIFY offsetChanged)
public:
    static constexpr size_t PieceLength = 5000;
    explicit Canvas(QQuickItem *parent = nullptr);
    ~Canvas() override;

    Card *card() const { return m_card; }
    void setTab(Card *k);
    qreal offset() const { return m_offset; }
    qreal total() const { return m_total; }
    qreal offsetX() const { return m_x; }
    qreal totalX() const { return m_wrapLines ? 0 : m_widest + 2 * m_margin; }
    qreal winX() const { return width() - toLeft(); }

    Q_INVOKABLE void toOffset(qreal p);
    Q_INVOKABLE void toOffsetX(qreal x);
    Q_INVOKABLE void cut();
    Q_INVOKABLE void copy();
    Q_INVOKABLE void insert();
    Q_INVOKABLE void eraseSelection();
    Q_INVOKABLE QPointF cursorSpot();
    QVariant inputMethodQuery(Qt::InputMethodQuery d) const override;
    QRectF charRectangle(size_t pos);
    size_t posAtPoint(QPointF pt);
Q_SIGNALS:
    void tabChanged();
    void designChanged();
    void offsetChanged();
    void rightClick(qreal x, qreal y);
    void zoom_in(int o);
protected:
    QSGNode *updatePaintNode(QSGNode *old, UpdatePaintNodeData *) override;
    void updatePolish() override;
    void geometryChange(const QRectF &freshOne, const QRectF &former) override;
    void itemChange(ItemChange z, const ItemChangeData &d) override;
    bool event(QEvent *u) override;
    void keyPressEvent(QKeyEvent *u) override;
    void inputMethodEvent(QInputMethodEvent *u) override;
    void mousePressEvent(QMouseEvent *u) override;
    void mouseMoveEvent(QMouseEvent *u) override;
    void mouseReleaseEvent(QMouseEvent *u) override;
    void mouseDoubleClickEvent(QMouseEvent *u) override;
    void wheelEvent(QWheelEvent *u) override;
    void hoverMoveEvent(QHoverEvent *u) override;
    void focusInEvent(QFocusEvent *u) override;
    void focusOutEvent(QFocusEvent *u) override;
private:
    struct Piece {
        quint64 number;
        size_t line, piece, od;
        int char_count;
        QString text;
        QTextLayout arrangement;
        qreal onTop = 0, tallness = 0, breadth = 0;
    };
    using PiecePtr = std::shared_ptr<Piece>;
    struct Shown { PiecePtr piece; qreal y; };
    struct Spot { PiecePtr piece; int character; };

    core::Doc &d() const { return m_card->d(); }
    bool ma() const { return m_card && m_card->status() == Card::IsDone; }
    size_t pieceCount(size_t line) const;
    PiecePtr piece(size_t line, size_t i);
    bool followingPiece(size_t &line, size_t &i) const;
    bool previousPiece(size_t &line, size_t &i) const;
    void layOut();
    void shiftBy(qreal dy);
    void alignEnd();
    ScrollPos lowestTop();
    qreal measure(size_t line, size_t pos) const;
    qreal toLeft() const;
    void revealCursor();
    void discard(size_t fromLine = 0);
    void redraw();
    void changeDesign();
    QTextCharFormat format(core::Kind d) const;
    QColor tint(const char *name) const { return m_colors.value(QLatin1String(name)).value<QColor>(); }
    int toUnit(const Piece &k, int character) const;
    int toChar(const Piece &k, int unit) const;
    Spot spot(size_t pos);
    QTextLine textLine(const Spot &m) const;
    qreal cursorX(const Spot &m) const;
    size_t posAt(const Piece &k, const QTextLine &l, qreal x) const;
    size_t textEnd(size_t line) const;
    size_t leftOf(size_t pos, bool word);
    size_t rightOf(size_t pos, bool word);
    size_t vertical(size_t pos, int line);
    std::pair<size_t, size_t> wordAt(size_t pos);
    std::pair<size_t, size_t> lineAt(size_t pos) const;
    void go(size_t pos, bool selection, bool keepX = false);
    void erase(size_t od, size_t end, int kind);
    void textLabel(const QString &t, int kind);
    void indent(bool more);
    void drag(QPointF pt);
    void toSelection();
    void startBlinking();
    void silence();
    static size_t len(QStringView t);

    QPointer<Card> m_card;
    bool m_wrapLines = true, m_numbersShown = false, m_monospace = false;
    int m_extent = 15, m_emphasisWeight = 650, m_textWeight = 500, m_margin = 16;
    QVariantMap m_colors;
    QFont m_textFont;
    qreal m_lineHeight = 20, m_charWidth = 8, m_digitWidth = 8;
    std::unordered_map<quint64, PiecePtr> m_pieces;
    std::vector<Shown> m_shown;
    quint64 m_following = 1;
    ScrollPos m_top;
    qreal m_x = 0, m_widest = 0, m_offset = 0, m_total = 0;
    bool m_validLength = false, m_shouldReveal = false, m_newNodes = true;
    // Preedit character (dead key, Chinese): visible but not yet in the text
    QString m_draftText;
    int m_draftCursor = 0;
    QList<QTextLayout::FormatRange> m_draftFormats;
    qreal m_targetX = -1;
    int m_granularity = 0;
    std::pair<size_t, size_t> m_defaults;
    bool m_dragging = false;
    QPointF m_pt;
    QElapsedTimer m_sinceDoubleClick;
    QTimer m_blinkTimer, m_edgeDrag, m_coloring;
    int m_blinkCount = 0;
    bool m_cursorLit = true;
};

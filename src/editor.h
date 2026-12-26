// SPDX-FileCopyrightText: 2026 Leven OS contributors
// SPDX-License-Identifier: GPL-3.0-or-later
#pragma once
#include "card.h"
#include <QAbstractListModel>
#include <QSettings>
#include <QSize>

// Tabs in the window, their restore after crash or close, and view options
class Editor : public QAbstractListModel
{
    Q_OBJECT
    Q_CLASSINFO("D-Bus Interface", "org.freedesktop.Application")
    Q_PROPERTY(int is_active READ is_active WRITE setActive NOTIFY activeChanged)
    Q_PROPERTY(Card *card READ card NOTIFY activeChanged)
    Q_PROPERTY(int count READ count NOTIFY countEdited)
    Q_PROPERTY(bool canRestore READ canRestore NOTIFY countEdited)
    Q_PROPERTY(bool wrapLines READ wrapLines WRITE setWrapLines NOTIFY optionsChanged)
    Q_PROPERTY(bool lineNumbers READ lineNumbers WRITE setLineNumbers NOTIFY optionsChanged)
    Q_PROPERTY(int extent READ extent WRITE setSize NOTIFY optionsChanged)
    Q_PROPERTY(bool monospaceText READ monospaceText NOTIFY optionsChanged)
    Q_PROPERTY(bool monospaceCode READ monospaceCode NOTIFY optionsChanged)
public:
    explicit Editor(QObject *parent = nullptr);
    // Claims the backups; false = a running editor took over the files, quit
    bool begin(const QStringList &arguments);

    int rowCount(const QModelIndex & = {}) const override { return int(m_tabs.size()); }
    QVariant data(const QModelIndex &i, int) const override { return QVariant::fromValue(m_tabs.at(i.row())); }
    QHash<int, QByteArray> roleNames() const override { return {{Qt::UserRole, "card"}}; }

    int is_active() const { return m_isActive; }
    void setActive(int i);
    Card *card() const { return m_tabs.value(m_isActive); }
    int count() const { return int(m_tabs.size()); }
    bool canRestore() const { return !m_closedList.empty(); }

    bool wrapLines() const { return m_options->value("wrapLines", true).toBool(); }
    bool lineNumbers() const { return m_options->value("lineNumbers", false).toBool(); }
    int extent() const { return std::clamp(m_options->value("extent", 15).toInt(), 8, 48); }
    bool monospaceText() const { return m_options->value("monospaceText", false).toBool(); }
    bool monospaceCode() const { return m_options->value("monospaceCode", true).toBool(); }
    void setWrapLines(bool yes) { writeOption("wrapLines", yes); }
    void setLineNumbers(bool yes) { writeOption("lineNumbers", yes); }
    void setSize(int v) { writeOption("extent", std::clamp(v, 8, 48)); }
    Q_INVOKABLE void setMonospace(bool code, bool yes) { writeOption(code ? "monospaceCode" : "monospaceText", yes); }

    Q_INVOKABLE void freshOne();
    Q_INVOKABLE void open_up(const QList<QUrl> &files);
    Q_INVOKABLE void closeUp(int i);
    Q_INVOKABLE void restoreClosed();
    Q_INVOKABLE void relocate(int origin, int destination);
    Q_INVOKABLE void following(int o) { if (count() > 1) setActive((m_isActive + o + count()) % count()); }
    // Before exit: write the tab list and wait for pending saves
    Q_INVOKABLE void terminate();
    Q_INVOKABLE void checkFiles();
    Q_INVOKABLE QUrl pickerFolder() const;

public Q_SLOTS:
    Q_SCRIPTABLE void Activate(const QVariantMap &data);
    Q_SCRIPTABLE void Open(const QStringList &addresses, const QVariantMap &data);
Q_SIGNALS:
    void activeChanged();
    void countEdited();
    void optionsChanged();
    void closeWindow();
    void toFront();
    void tabClosed(const QString &label);
private:
    void writeOption(const char *key, const QVariant &v);
    Card *add(const core::TabMeta &meta, int destination);
    void noteDown();
    void writeList();
    void takeOverToken(const QVariantMap &data);

    QString m_folder;
    QList<Card *> m_tabs;
    int m_isActive = -1;
    std::vector<core::TabMeta> m_closedList;
    std::unique_ptr<QSettings> m_options;
    std::shared_ptr<rust::Box<core::HeldLock>> m_heldLock;
    std::shared_ptr<rust::Box<core::Saver>> m_saver;
    std::shared_ptr<rust::Box<core::Tracker>> m_tracker;
    QTimer m_listLater, m_checkLater;
};

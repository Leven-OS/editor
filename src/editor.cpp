// SPDX-FileCopyrightText: 2026 Leven OS contributors
// SPDX-License-Identifier: GPL-3.0-or-later
#include "editor.h"
#include <QDBusConnection>
#include <QDBusMessage>
#include <QDateTime>
#include <QDir>
#include <QFileInfo>
#include <QSocketNotifier>
#include <QStandardPaths>
#include <QThread>

using namespace Qt::StringLiterals;
static const QString Service = QStringLiteral(PROJECT_ID ".editor");
static const QString Object = u"/"_s + QString(Service).replace(u'.', u'/');

Editor::Editor(QObject *parent) : QAbstractListModel(parent)
{
    m_folder = QStandardPaths::writableLocation(QStandardPaths::GenericStateLocation) + u"/" PROJECT_ID "/editor"_s;
    m_options = std::make_unique<QSettings>(m_folder + u"/view_display.ini"_s, QSettings::IniFormat);
    m_listLater.setSingleShot(true);
    m_listLater.setInterval(150);
    connect(&m_listLater, &QTimer::timeout, this, &Editor::writeList);
    m_checkLater.setSingleShot(true);
    m_checkLater.setInterval(200);
    connect(&m_checkLater, &QTimer::timeout, this, &Editor::checkFiles);
}

bool Editor::begin(const QStringList &arguments)
{
    QStringList addresses;
    for (const QString &a : arguments)
        addresses << QUrl::fromUserInput(a, QDir::currentPath(), QUrl::AssumeLocalFile).toString(QUrl::FullyEncoded);

    auto bus = QDBusConnection::sessionBus();
    const QString base = m_folder;
    for (int i = 2; !m_heldLock; ++i) {
        try {
            m_heldLock = share(core::lock(ToRust(m_folder)));
        } catch (const rust::Error &e) {
            // Empty message = another editor holds the backups; hand it the files and quit
            if (*e.what() == 0) {
                QVariantMap data;
                if (const auto t = qgetenv("XDG_ACTIVATION_TOKEN"); !t.isEmpty())
                    data.insert(u"activation-token"_s, QString::fromUtf8(t));
                for (int attempt = 0; attempt < 20 && bus.isConnected(); ++attempt) {
                    auto z = QDBusMessage::createMethodCall(Service, Object, u"org.freedesktop.Application"_s, addresses.isEmpty() ? u"Activate"_s : u"Open"_s);
                    if (!addresses.isEmpty())
                        z << addresses;
                    z << data;
                    if (bus.call(z, QDBus::Block, 5000).type() == QDBusMessage::ReplyMessage)
                        return false;
                    QThread::msleep(100);
                }
            } else {
                break; // Folder cannot be created; typing works, the tab says there is no backup
            }
            // Running elsewhere (no shared bus): own backups alongside
            m_folder = base + QString::number(i);
        }
    }
    bus.registerObject(Object, this, QDBusConnection::ExportScriptableSlots);
    bus.registerService(Service);

    m_saver = share(core::new_saver(ToRust(m_folder)));
    m_tracker = share(core::new_watcher());
    if (const int fd = (*m_tracker)->descriptor(); fd >= 0) {
        auto *n = new QSocketNotifier(fd, QSocketNotifier::Read, this);
        connect(n, &QSocketNotifier::activated, this, [this] { (*m_tracker)->selection(); if (!m_checkLater.isActive()) m_checkLater.start(); });
    }

    const auto session = core::load_session(ToRust(m_folder));
    const auto ted = QDateTime::currentSecsSinceEpoch();
    int chosenItem = 0;
    for (const auto &m : session.tabs) {
        if (m.closed == 0) {
            if (m.id == session.is_active)
                chosenItem = count();
            add(m, count());
        } else if (m.changed && ted - m.closed > 90 * 86400) {
            core::erase_backup(ToRust(m_folder), m.id);
        } else {
            m_closedList.push_back(m);
        }
    }
    if (!m_tabs.isEmpty())
        setActive(chosenItem);
    if (!addresses.isEmpty())
        Open(addresses, {});
    if (m_tabs.isEmpty())
        freshOne();
    return true;
}

void Editor::writeOption(const char *key, const QVariant &v)
{
    m_options->setValue(key, v);
    Q_EMIT optionsChanged();
}

Card *Editor::add(const core::TabMeta &meta, int destination)
{
    auto *k = new Card(m_folder, meta, this);
    connect(k, &Card::descriptionChanged, this, &Editor::noteDown);
    connect(k, &Card::changedEdited, this, &Editor::noteDown);
    beginInsertRows({}, destination, destination);
    m_tabs.insert(destination, k);
    if (m_isActive >= destination)
        ++m_isActive;
    endInsertRows();
    Q_EMIT countEdited();
    noteDown();
    return k;
}

void Editor::setActive(int i)
{
    if (i < 0 || i >= count())
        return;
    m_isActive = i;
    m_tabs[i]->load();
    Q_EMIT activeChanged();
    noteDown();
}

void Editor::freshOne()
{
    core::TabMeta m{};
    m.id = stringValue(Card::newId());
    add(m, m_isActive + 1);
    setActive(m_isActive + 1);
}

void Editor::open_up(const QList<QUrl> &files)
{
    for (const QUrl &u : files) {
        if (!u.isLocalFile())
            continue;
        const QString path = QDir::cleanPath(QFileInfo(u.toLocalFile()).absoluteFilePath());
        const auto je = std::find_if(m_tabs.cbegin(), m_tabs.cend(), [&](Card *k) { return k->path() == path; });
        if (je != m_tabs.cend()) {
            setActive(int(je - m_tabs.cbegin()));
            if ((*je)->status() == Card::Failure)
                (*je)->load();
            continue;
        }
        core::TabMeta m{};
        m.id = stringValue(Card::newId());
        m.path = stringValue(path);
        Card *blankTab = card() && card()->isBlankNew() ? card() : nullptr;
        add(m, m_isActive + 1);
        setActive(m_isActive + 1);
        if (blankTab)
            closeUp(int(m_tabs.indexOf(blankTab)));
    }
}

void Editor::closeUp(int i)
{
    if (i < 0 || i >= count())
        return;
    Card *k = m_tabs[i];
    const bool blankTab = k->isBlankNew(), isDraft = k->changed() && !blankTab;
    if (count() == 1 && !isDraft) {
        if (!blankTab) {
            auto m = k->meta();
            m.closed = QDateTime::currentSecsSinceEpoch();
            m_closedList.push_back(m);
        }
    }
    const bool end = count() == 1 && !isDraft;
    if (count() == 1 && isDraft)
        freshOne();
    if (!end && !blankTab) {
        auto m = k->meta();
        m.closed = QDateTime::currentSecsSinceEpoch();
        m_closedList.push_back(m);
        const auto cleanCount = std::count_if(m_closedList.begin(), m_closedList.end(), [](const auto &z) { return !z.changed; });
        if (cleanCount > 20)
            m_closedList.erase(std::find_if(m_closedList.begin(), m_closedList.end(), [](const auto &z) { return !z.changed; }));
    }
    if (blankTab)
        k->discardBackup();
    i = int(m_tabs.indexOf(k));
    beginRemoveRows({}, i, i);
    m_tabs.removeAt(i);
    const bool previousValue = i == m_isActive;
    if (i < m_isActive || m_isActive >= count())
        --m_isActive;
    endRemoveRows();
    k->deleteLater();
    if (end) {
        writeList();
        Q_EMIT activeChanged();
        Q_EMIT closeWindow();
        return;
    }
    if (previousValue)
        setActive(m_isActive);
    else
        Q_EMIT activeChanged();
    Q_EMIT countEdited();
    noteDown();
    if (isDraft)
        Q_EMIT tabClosed(k->label());
}

void Editor::restoreClosed()
{
    if (m_closedList.empty())
        return;
    auto m = m_closedList.back();
    m_closedList.pop_back();
    m.closed = 0;
    Card *blankTab = card() && card()->isBlankNew() ? card() : nullptr;
    add(m, m_isActive + 1);
    setActive(m_isActive + 1);
    if (blankTab)
        closeUp(int(m_tabs.indexOf(blankTab)));
}

void Editor::relocate(int origin, int destination)
{
    if (origin == destination || origin < 0 || destination < 0 || origin >= count() || destination >= count())
        return;
    Card *a = card();
    beginMoveRows({}, origin, origin, {}, destination > origin ? destination + 1 : destination);
    m_tabs.move(origin, destination);
    m_isActive = int(m_tabs.indexOf(a));
    endMoveRows();
    Q_EMIT activeChanged();
    noteDown();
}

void Editor::noteDown()
{
    if (!m_listLater.isActive())
        m_listLater.start();
}

void Editor::writeList()
{
    rust::Vec<core::TabMeta> tabs;
    rust::Vec<rust::String> paths;
    for (Card *k : std::as_const(m_tabs)) {
        const auto m = k->meta();
        if (!m.path.empty())
            paths.push_back(m.path);
        tabs.push_back(m);
    }
    for (const auto &m : m_closedList)
        tabs.push_back(m);
    (*m_saver)->save(tabs, ToRust(card() ? card()->id() : QString()));
    (*m_tracker)->track(paths);
}

void Editor::terminate()
{
    m_listLater.stop();
    writeList();
    m_options->sync();
    if (auto *pool = QThreadPool::globalInstance())
        pool->waitForDone();
    // Deliver save results so backups of saved files get dropped
    QCoreApplication::sendPostedEvents(qApp, QEvent::MetaCall);
    writeList();
}

void Editor::checkFiles()
{
    for (Card *k : std::as_const(m_tabs))
        k->checkDisk();
}

QUrl Editor::pickerFolder() const
{
    if (card() && !card()->path().isEmpty())
        return QUrl::fromLocalFile(QFileInfo(card()->path()).absolutePath());
    return QUrl::fromLocalFile(QStandardPaths::writableLocation(QStandardPaths::DocumentsLocation));
}

void Editor::takeOverToken(const QVariantMap &data)
{
    if (const auto t = data.value(u"activation-token"_s).toString(); !t.isEmpty())
        qputenv("XDG_ACTIVATION_TOKEN", t.toUtf8());
    Q_EMIT toFront();
}
void Editor::Activate(const QVariantMap &data) { takeOverToken(data); }
void Editor::Open(const QStringList &addresses, const QVariantMap &data)
{
    QList<QUrl> u;
    for (const QString &a : addresses)
        u << QUrl(a);
    open_up(u);
    takeOverToken(data);
}

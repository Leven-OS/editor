// SPDX-FileCopyrightText: 2026 Leven OS contributors
// SPDX-License-Identifier: GPL-3.0-or-later
#include "card.h"
#include <QFileInfo>
#include <QRandomGenerator>

using namespace Qt::StringLiterals;

Card::Card(const QString &folder, const core::TabMeta &meta, QObject *parent)
    : QObject(parent), m_folder(folder), m_meta(meta), m_cursor(meta.cursor), m_anchor(meta.anchor), m_firstLine(fromRust(meta.label))
{
    m_wordsLater.setSingleShot(true);
    connect(&m_wordsLater, &QTimer::timeout, this, &Card::computeWords);
    m_searchLater.setSingleShot(true);
    m_searchLater.setInterval(150);
    connect(&m_searchLater, &QTimer::timeout, this, &Card::runSearch);
    // The backup is appended at once; this only syncs it to disk and checks it
    m_toDisk.setSingleShot(true);
    m_toDisk.setInterval(1000);
    connect(&m_toDisk, &QTimer::timeout, this, [this] {
        if (m_status != IsDone)
            return;
        const bool success = d().check_backup();
        d().sync();
        if (!success)
            tellBox(BackupFailed, tr("Unsaved text cannot be backed up right now. Save the file, or free up some disk space."));
        else if (m_telling == BackupFailed)
            tellBox(Nothing);
    });
    m_progressLater.setInterval(100);
    connect(&m_progressLater, &QTimer::timeout, this, &Card::progressChanged);
}

QString Card::newId() { return QString::number(QRandomGenerator::system()->generate64(), 16); }

QString Card::label() const
{
    if (!m_meta.path.empty())
        return QFileInfo(path()).fileName();
    return m_firstLine.isEmpty() ? tr("Untitled") : m_firstLine;
}

QString Card::suggestedName() const
{
    if (!m_meta.path.empty())
        return QFileInfo(path()).fileName();
    QString j = label();
    for (QChar &z : j)
        if (z == u'/' || z.category() == QChar::Other_Control)
            z = u' ';
    j = j.simplified();
    while (j.startsWith(u'.'))
        j.remove(0, 1);
    return (j.isEmpty() ? tr("Untitled") : j) + u".txt"_s;
}

QString Card::encodingTitle() const
{
    switch (m_meta.encoding) {
    case core::TextEncoding::Utf8Bom: return tr("UTF-8 with BOM");
    case core::TextEncoding::Utf16Le: case core::TextEncoding::Utf16LeBom: return u"UTF-16"_s;
    case core::TextEncoding::Utf16Be: case core::TextEncoding::Utf16BeBom: return u"UTF-16 BE"_s;
    case core::TextEncoding::Windows1250: return u"Windows-1250"_s;
    case core::TextEncoding::Latin2: return u"ISO 8859-2"_s;
    default: return u"UTF-8"_s;
    }
}
QString Card::lineEndingsTitle() const
{
    switch (m_meta.line_endings) {
    case core::LineEndings::Crlf: return tr("Windows line endings");
    case core::LineEndings::Cr: return tr("old Mac line endings");
    case core::LineEndings::Mixed: return tr("mixed line endings");
    default: return tr("Linux line endings");
    }
}

core::TabMeta Card::meta() const
{
    core::TabMeta m = m_meta;
    m.cursor = m_cursor;
    m.anchor = m_anchor;
    m.changed = changed();
    m.label = stringValue(m_firstLine);
    if (m_status == IsDone)
        m.top = d().beginning(top.line);
    return m;
}

void Card::tellBox(Telling kind, const QString &text)
{
    if (kind == m_telling && text == m_tellingText)
        return;
    m_telling = kind;
    m_tellingText = text;
    Q_EMIT tellingChanged();
}

// --- Loading

void Card::load()
{
    if (m_status == Loading || m_status == IsDone)
        return;
    if (m_meta.path.empty() && !m_meta.changed) {
        m_doc = share(core::new_document(ToRust(m_folder), m_meta));
        m_cursor = m_anchor = 0;
        m_status = IsDone;
        Q_EMIT statusChanged();
        Q_EMIT textChanged(0);
        return;
    }
    m_status = Loading;
    m_procedure = share(core::new_progress());
    m_progressLater.start();
    Q_EMIT statusChanged();
    inBackground(this, [s = m_folder, m = m_meta, p = m_procedure] { return share(core::load(ToRust(s), m, -1, **p)); },
        [this](const std::shared_ptr<rust::Box<core::LoadingResult>> &v) {
            core::LoadingResult &n = **v;
            m_progressLater.stop();
            const core::Outcome result = n.result();
            if (result.error != core::Failure::NoneX) {
                m_status = Failure;
                tellBox(Nothing);
                m_tellingText = errorAsText(result);
                Q_EMIT tellingChanged();
                Q_EMIT statusChanged();
                return;
            }
            const size_t originalTop = m_meta.top;
            receive(n);
            m_doc = share(n.doc());
            m_status = IsDone;
            m_cursor = std::min(m_cursor, d().char_count());
            m_anchor = std::min(m_anchor, d().char_count());
            top = {d().line_at(originalTop), 0, 0};
            m_changed = d().changed();
            recognizeSyntax();
            if (n.differs_on_disk()) {
                if (const auto o = core::fingerprint(m_meta.path); o.exists) {
                    tellBox(ChangedOnDisk, tr("Another program has changed this file since you last saved it."));
                } else {
                    m_meta.fingerprint = o;
                    tellBox(Notification, tr("The file is no longer on the disk. Your text is safe here, saving creates the file again."));
                }
            }
            Q_EMIT statusChanged();
            Q_EMIT changedEdited();
            Q_EMIT descriptionChanged();
            Q_EMIT textChanged(0);
            Q_EMIT cursorChanged(false);
            computeWords();
        });
}

void Card::receive(core::LoadingResult &n)
{
    const auto m = n.meta();
    m_meta.path = m.path;
    m_meta.encoding = m.encoding;
    m_meta.line_endings = m.line_endings;
    m_meta.fingerprint = m.fingerprint;
    const auto reason = n.reason();
    m_readOnly = reason != core::ReadOnlyReason::Nil;
    const bool warningOnly = reason == core::ReadOnlyReason::NotText || reason == core::ReadOnlyReason::DamagedOnes;
    if (m_readOnly)
        tellBox(warningOnly ? NotText : ReadOnly, reasonAsText(n));
    else if (m_telling == ReadOnly || m_telling == NotText)
        tellBox(Nothing);
}

QString Card::reasonAsText(const core::LoadingResult &n)
{
    switch (n.reason()) {
    case core::ReadOnlyReason::ForeignFile: {
        const QString who = fromRust(n.owner());
        return who == "root"_L1 ? tr("Read only: this file belongs to the system administrator.") : tr("Read only: this file belongs to the user %1.").arg(who);
    }
    case core::ReadOnlyReason::WriteDenied: return tr("Read only: writing to this file is turned off in its permissions.");
    case core::ReadOnlyReason::ReadOnlyDisk: return tr("Read only: the disk with this file does not allow writing.");
    case core::ReadOnlyReason::NotText: return tr("This does not look like a text file. Editing could damage it.");
    case core::ReadOnlyReason::DamagedOnes: return tr("Some characters could not be read. Saving would overwrite them.");
    default: return {};
    }
}

QString Card::errorAsText(const core::Outcome &v) const
{
    switch (v.error) {
    case core::Failure::Missing: return tr("The file or its folder does not exist.");
    case core::Failure::Access: return tr("You do not have permission for this file or folder.");
    case core::Failure::ReadOnlyDisk: return tr("The disk does not allow writing.");
    case core::Failure::DiskFull: return tr("The disk is full.");
    case core::Failure::NotAFile: return tr("This is not a file with text.");
    case core::Failure::TooBig: return tr("The file is too large, the limit is 1 GB.");
    case core::Failure::Cancelled: return tr("Opening was cancelled.");
    default: return fromRust(v.detail);
    }
}

void Card::loadAgain(int forced, bool notify)
{
    if (m_status != IsDone || m_loadingFromDisk || m_meta.path.empty())
        return;
    m_loadingFromDisk = true;
    auto m = m_meta;
    // Different id: reads the file, not the tab's backup
    m.id = stringValue(u"fromDrive");
    m_procedure = share(core::new_progress());
    const auto status = d().status();
    inBackground(this, [s = m_folder, m, forced, p = m_procedure, sn = share(d().shot())] {
        auto n = share(core::load(ToRust(s), m, forced, **p));
        return std::pair(n, (*n)->same(**sn)); },
        [this, status, notify, forced](const auto &v) {
            m_loadingFromDisk = false;
            core::LoadingResult &n = **v.first;
            if (n.result().error != core::Failure::NoneX) {
                tellBox(SaveError, tr("The file could not be read. %1").arg(errorAsText(n.result())));
                return;
            }
            if (notify && d().status() != status) {
                tellBox(ChangedOnDisk, tr("Another program has changed this file since you last saved it."));
                return;
            }
            const bool same = v.second && forced < 0;
            const auto r = d().line_at(m_cursor), column = m_cursor - d().beginning(r);
            if (m_telling == ChangedOnDisk || m_telling == Notification)
                tellBox(Nothing);
            receive(n);
            if (!same) {
                d().swap_contents(*n.shot(), m_cursor, m_anchor);
                const auto line = std::min(r, d().line_count() - 1);
                m_cursor = m_anchor = std::min(d().beginning(line) + column, d().end(line));
            }
            d().mark_saved(d().status(), meta());
            recognizeSyntax();
            if (notify && !same && m_telling == Nothing)
                tellBox(Notification, tr("Another program has changed this file. You are looking at the new version."));
            Q_EMIT descriptionChanged();
            afterChange(0);
        });
}

void Card::loadFromDisk() { loadAgain(-1, false); }
void Card::readAs(int encoding) { loadAgain(encoding, false); }

void Card::editAnyway()
{
    m_readOnly = false;
    tellBox(Nothing);
    Q_EMIT descriptionChanged();
}

void Card::checkDisk()
{
    if (m_status != IsDone || m_meta.path.empty())
        return;
    if (m_saving) {
        m_checkAfter = true;
        return;
    }
    const auto o = core::fingerprint(m_meta.path);
    if (o == m_meta.fingerprint)
        return;
    if (!o.exists) {
        if (m_meta.fingerprint.exists) {
            m_meta.fingerprint = o;
            d().mark_unsaved();
            tellBox(Notification, tr("The file is no longer on the disk. Your text is safe here, saving creates the file again."));
            afterChange(size_t(-1));
        }
        return;
    }
    if (m_telling == ChangedOnDisk)
        return;
    if (!changed())
        loadAgain(-1, true);
    else
        tellBox(ChangedOnDisk, tr("Another program has changed this file since you last saved it."));
}

// --- Saving

void Card::save(bool always)
{
    if (m_status != IsDone || m_meta.path.empty())
        return;
    if (m_saving) {
        m_saveAgain = true;
        return;
    }
    if (m_readOnly) {
        Q_EMIT tellingChanged();
        return;
    }
    m_saving = true;
    Q_EMIT statusChanged();
    struct V { core::Outcome result; core::Fingerprint fingerprint; };
    auto sn = share(d().shot());
    const auto status = (*sn)->status();
    inBackground(this, [sn, m = m_meta, always] {
        core::Fingerprint o = m.fingerprint;
        auto v = (*sn)->save(m.path, m.encoding, m.line_endings, o, always);
        return V{std::move(v), o}; },
        [this, status, k = m_meta.encoding, line_endings = m_meta.line_endings](const V &v) {
            m_saving = false;
            const auto error = v.result.error;
            if (error == core::Failure::NoneX) {
                m_meta.fingerprint = v.fingerprint;
                d().mark_saved(status, meta());
                // Encoding changed during the save is not on disk yet
                if (k != m_meta.encoding || line_endings != m_meta.line_endings)
                    d().mark_unsaved();
                if (m_telling != ReadOnly && m_telling != NotText)
                    tellBox(Nothing);
                recognizeSyntax();
                afterChange(size_t(-1));
                Q_EMIT saved();
            } else if (error == core::Failure::Changed) {
                tellBox(ChangedOnDisk, tr("Nothing was saved: another program has changed this file in the meantime."));
            } else if (error == core::Failure::CannotWrite) {
                tellBox(CannotWrite, tr("Nothing was saved: %1 cannot store the character “%2” on line %3.").arg(encodingTitle(), fromRust(v.result.detail)).arg(v.result.line + 1));
            } else {
                tellBox(SaveError, tr("The file was not saved. %1 Your text is safe here.").arg(errorAsText(v.result)));
            }
            Q_EMIT statusChanged();
            if (const QUrl destination = std::exchange(m_saveAsAfter, {}); !destination.isEmpty()) {
                m_saveAgain = false;
                saveAs(destination);
                return;
            }
            if (std::exchange(m_saveAgain, false) && error == core::Failure::NoneX)
                save();
            if (std::exchange(m_checkAfter, false))
                checkDisk();
        });
}

void Card::saveAs(const QUrl &file)
{
    if (m_status != IsDone || !file.isLocalFile())
        return;
    if (m_saving) {
        m_saveAsAfter = file;
        return;
    }
    struct V { core::Outcome result; core::Fingerprint fingerprint; };
    auto m = m_meta;
    m.path = stringValue(file.toLocalFile());
    auto sn = share(d().shot());
    const auto status = (*sn)->status();
    m_saving = true;
    Q_EMIT statusChanged();
    inBackground(this, [sn, m] {
        core::Fingerprint o = m.fingerprint;
        auto v = (*sn)->save(m.path, m.encoding, m.line_endings, o, true);
        return V{std::move(v), o}; },
        [this, status, path = m.path, k = m.encoding, line_endings = m.line_endings](const V &v) {
            m_saving = false;
            if (v.result.error == core::Failure::NoneX) {
                m_meta.path = path;
                m_meta.fingerprint = v.fingerprint;
                m_readOnly = false;
                d().mark_saved(status, meta());
                if (k != m_meta.encoding || line_endings != m_meta.line_endings)
                    d().mark_unsaved();
                tellBox(Nothing);
                recognizeSyntax();
                Q_EMIT descriptionChanged();
                afterChange(0);
                Q_EMIT saved();
            } else if (v.result.error == core::Failure::CannotWrite) {
                tellBox(CannotWrite, tr("Nothing was saved: %1 cannot store the character “%2” on line %3.").arg(encodingTitle(), fromRust(v.result.detail)).arg(v.result.line + 1));
            } else {
                tellBox(SaveError, tr("The file was not saved. %1 Your text is safe here.").arg(errorAsText(v.result)));
            }
            Q_EMIT statusChanged();
            m_checkAfter = false;
            if (const QUrl destination = std::exchange(m_saveAsAfter, {}); !destination.isEmpty()) {
                m_saveAgain = false;
                saveAs(destination);
                return;
            }
            if (std::exchange(m_saveAgain, false) && v.result.error == core::Failure::NoneX)
                save();
        });
}

void Card::saveIn(int encoding)
{
    if (!isEditable() || encoding == int(m_meta.encoding))
        return;
    m_meta.encoding = core::TextEncoding(encoding);
    d().set_meta(meta());
    d().mark_unsaved();
    if (m_telling == CannotWrite)
        tellBox(Nothing);
    Q_EMIT descriptionChanged();
    afterChange(size_t(-1));
}

void Card::setLineEndings(int line_endings)
{
    const auto k = core::LineEndings(line_endings);
    if (!isEditable() || k == m_meta.line_endings)
        return;
    // Mixed endings are in the text as they were, unifying them is a text edit
    if (m_meta.line_endings == core::LineEndings::Mixed) {
        QString t = fromRust(d().text(0, d().char_count()));
        t.replace("\r\n"_L1, "\n"_L1).replace(u'\r', u'\n');
        modify(0, d().char_count(), t);
        setCursor(0, 0);
    }
    m_meta.line_endings = k;
    d().set_meta(meta());
    d().mark_unsaved();
    Q_EMIT descriptionChanged();
    afterChange(size_t(-1));
}

void Card::discardBackup()
{
    if (m_status == IsDone)
        d().discard_backup();
    else
        core::erase_backup(ToRust(m_folder), m_meta.id);
}

// --- Edits

void Card::modify(size_t od, size_t erase, const QString &insert, int kind)
{
    if (!isEditable())
        return;
    QString t = insert;
    if (t.contains(u'\r'))
        t.replace("\r\n"_L1, "\n"_L1).replace(u'\r', u'\n');
    const ToRust text(t);
    const auto line = d().line_at(od);
    d().modify(od, erase, text, uint8_t(kind), m_cursor, m_anchor);
    qsizetype char_count = t.size();
    for (qsizetype i = 0; i + 1 < t.size(); ++i)
        if (t[i].isHighSurrogate() && t[i + 1].isLowSurrogate())
            --char_count;
    m_cursor = m_anchor = od + size_t(char_count);
    m_replaced = -1;
    afterChange(line);
}

void Card::back()
{
    if (!isEditable())
        return;
    const auto z = d().undo();
    if (!z.ok)
        return;
    m_cursor = z.cursor;
    m_anchor = z.anchor;
    afterChange(d().line_at(z.od));
}
void Card::again()
{
    if (!isEditable())
        return;
    const auto z = d().redo();
    if (!z.ok)
        return;
    m_cursor = m_anchor = z.cursor;
    afterChange(d().line_at(z.od));
}

// fromLine: first line to redraw, -1 = text unchanged
void Card::afterChange(size_t fromLine)
{
    if (fromLine != size_t(-1)) {
        alignDescription();
        m_wordsLater.start(d().byte_count() > 5'000'000 ? 1500 : 250);
        if (m_searcher)
            m_searchLater.start();
        if (!m_toDisk.isActive())
            m_toDisk.start();
        Q_EMIT textChanged(fromLine);
        Q_EMIT cursorChanged(true);
        Q_EMIT matchesChanged();
    }
    if (m_changed != d().changed()) {
        m_changed = d().changed();
        Q_EMIT changedEdited();
    }
}

void Card::alignDescription()
{
    if (!m_meta.path.empty())
        return;
    QString j;
    for (size_t r = 0; r < std::min<size_t>(d().line_count(), 5) && j.isEmpty(); ++r)
        j = fromRust(d().text(d().beginning(r), std::min(d().end(r), d().beginning(r) + 80))).simplified();
    if (j.size() > 40) {
        j.truncate(40);
        if (j.back().isHighSurrogate())
            j.chop(1);
        if (const auto m = j.lastIndexOf(u' '); m > 15)
            j.truncate(m);
    }
    if (j != m_firstLine) {
        m_firstLine = j;
        Q_EMIT descriptionChanged();
    }
}

void Card::recognizeSyntax()
{
    if (m_meta.path.empty())
        return;
    const auto s = core::recognize_syntax(ToRust(label()), d().text(0, 200));
    if (s != m_syntax) {
        m_syntax = s;
        Q_EMIT descriptionChanged();
        Q_EMIT textChanged(0);
    }
    d().set_syntax(s);
}

void Card::setCursor(size_t cursor, size_t anchor, bool shouldReveal)
{
    if (m_status != IsDone)
        return;
    cursor = std::min(cursor, d().char_count());
    anchor = std::min(anchor, d().char_count());
    const bool change = cursor != m_cursor || anchor != m_anchor;
    if (change) {
        const bool hadSelection = m_cursor != m_anchor;
        m_cursor = cursor;
        m_anchor = anchor;
        d().seal();
        if (hadSelection || m_cursor != m_anchor)
            m_wordsLater.start(200);
    }
    Q_EMIT cursorChanged(shouldReveal);
    if (change && m_searcher)
        Q_EMIT matchesChanged();
}

void Card::toLine(int line)
{
    const auto z = d().beginning(std::min(size_t(std::max(line, 1) - 1), d().line_count() - 1));
    setCursor(z, z);
}

QString Card::chosenText() const { return m_status == IsDone ? fromRust(d().text(selectionFrom(), selectionEnd())) : QString(); }

void Card::computeWords()
{
    if (m_status != IsDone)
        return;
    if (m_countingWords) {
        m_wordsLater.start(300);
        return;
    }
    m_countingWords = true;
    const bool selection = m_cursor != m_anchor;
    // shot() would close the undo step; this runs mid-typing
    inBackground(this, [sn = share(d().view()), od = selection ? selectionFrom() : 0, end = selection ? selectionEnd() : d().char_count()] { return (*sn)->word_count(od, end); },
        [this](size_t n) {
            m_countingWords = false;
            m_wordCount = int(n);
            Q_EMIT wordCountChanged();
        });
}

// --- Search

void Card::search(const QString &query, bool extent, bool whole_word, bool is_regex)
{
    m_expressionError.clear();
    m_replaced = -1;
    m_searcher.reset();
    if (!query.isEmpty()) {
        try {
            m_searcher = share(core::new_searcher(ToRust(query), extent, whole_word, is_regex));
        } catch (const rust::Error &e) {
            m_expressionError = QString::fromUtf8(e.what());
        }
    }
    m_jumpPending = true;
    if (m_searcher && m_status == IsDone) {
        runSearch();
    } else {
        m_searchLater.stop();
        m_isSearching = false;
        if (m_status == IsDone)
            d().set_matches({});
        Q_EMIT matchesChanged();
    }
}

void Card::cancelSearch()
{
    search({}, false, false, false);
    m_jumpPending = false;
}

void Card::runSearch()
{
    if (!m_searcher || m_status != IsDone)
        return;
    m_isSearching = true;
    Q_EMIT matchesChanged();
    if (m_searchRunning)
        return;
    m_searchRunning = true;
    auto sn = share(d().view());
    inBackground(this, [h = m_searcher, sn] { return std::pair(h, core::find(**h, **sn)); },
        [this, status = (*sn)->status()](const auto &v) {
            m_searchRunning = false;
            if (!m_searcher)
                return;
            if (v.first != m_searcher || status != d().status()) {
                runSearch();
                return;
            }
            m_isSearching = false;
            d().set_matches(v.second);
            if (std::exchange(m_jumpPending, false) && d().match_count() > 0) {
                const auto i = d().match_from(m_searchFrom);
                const auto n = d().found_match(i < d().match_count() ? i : 0);
                setCursor(n.end, n.od);
            }
            Q_EMIT matchesChanged();
        });
}

int Card::matchOrder() const
{
    if (m_status != IsDone || m_cursor == m_anchor)
        return 0;
    const auto i = d().match_from(selectionFrom());
    if (i >= d().match_count())
        return 0;
    const auto n = d().found_match(i);
    return n.od == selectionFrom() && n.end == selectionEnd() ? int(i) + 1 : 0;
}

void Card::followingMatch(bool forward)
{
    if (m_status != IsDone || d().match_count() == 0)
        return;
    const auto n = d().match_count();
    size_t i = d().match_from(forward ? selectionEnd() : selectionFrom());
    i = forward ? i % n : (i + n - 1) % n;
    const auto v = d().found_match(i);
    setCursor(v.end, v.od);
    m_searchFrom = v.od;
}

void Card::replace(const QString &instead)
{
    if (!isEditable() || !m_searcher)
        return;
    if (const int i = matchOrder()) {
        const auto n = d().found_match(size_t(i - 1));
        rust::String t;
        if (d().replacement(**m_searcher, n, ToRust(instead), t))
            modify(n.od, n.end - n.od, fromRust(t));
    }
    followingMatch(true);
}

void Card::replaceAll(const QString &instead)
{
    if (!isEditable() || !m_searcher)
        return;
    m_locked = true;
    struct V { std::shared_ptr<rust::Box<core::Shot>> text; size_t how_many; };
    inBackground(this, [h = m_searcher, sn = share(d().shot()), instead] {
        size_t n = 0;
        auto t = share(core::replace_all(**h, **sn, ToRust(instead), n));
        return V{t, n}; },
        [this](const V &v) {
            m_locked = false;
            const auto r = d().line_at(m_cursor);
            if (v.how_many > 0) {
                d().swap_contents(**v.text, m_cursor, m_anchor);
                m_cursor = m_anchor = d().beginning(std::min(r, d().line_count() - 1));
                afterChange(0);
            }
            m_replaced = int(v.how_many);
            Q_EMIT matchesChanged();
        });
}

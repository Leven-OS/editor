// SPDX-FileCopyrightText: 2026 Leven OS contributors
// SPDX-License-Identifier: GPL-3.0-or-later
#pragma once
#include "background.h"
#include <QObject>
#include <QTimer>
#include <QUrl>

// Draw origin: line, its chunk and pixel offset
struct ScrollPos { size_t line = 0, piece = 0; qreal dy = 0; };

// One tab: core text, cursor, saving, search and messages above the text
class Card : public QObject
{
    Q_OBJECT
    Q_PROPERTY(QString label READ label NOTIFY descriptionChanged)
    Q_PROPERTY(QString path READ path NOTIFY descriptionChanged)
    Q_PROPERTY(QString suggestedName READ suggestedName NOTIFY descriptionChanged)
    Q_PROPERTY(bool changed READ changed NOTIFY changedEdited)
    Q_PROPERTY(Status status READ status NOTIFY statusChanged)
    Q_PROPERTY(bool readOnly READ readOnly NOTIFY descriptionChanged)
    Q_PROPERTY(bool saving READ saving NOTIFY statusChanged)
    Q_PROPERTY(int per_mille READ per_mille NOTIFY progressChanged)
    Q_PROPERTY(int encoding READ encoding NOTIFY descriptionChanged)
    Q_PROPERTY(QString encodingTitle READ encodingTitle NOTIFY descriptionChanged)
    Q_PROPERTY(int line_endings READ line_endings NOTIFY descriptionChanged)
    Q_PROPERTY(QString lineEndingsTitle READ lineEndingsTitle NOTIFY descriptionChanged)
    Q_PROPERTY(bool code READ code NOTIFY descriptionChanged)
    Q_PROPERTY(bool canUndo READ canUndo NOTIFY textChanged)
    Q_PROPERTY(bool canRedo READ canRedo NOTIFY textChanged)
    Q_PROPERTY(int line_count READ line_count NOTIFY textChanged)
    Q_PROPERTY(int line READ line NOTIFY cursorChanged)
    Q_PROPERTY(int column READ column NOTIFY cursorChanged)
    Q_PROPERTY(int chosenCount READ chosenCount NOTIFY cursorChanged)
    Q_PROPERTY(int word_count READ word_count NOTIFY wordCountChanged)
    Q_PROPERTY(Telling telling READ telling NOTIFY tellingChanged)
    Q_PROPERTY(QString tellingText READ tellingText NOTIFY tellingChanged)
    Q_PROPERTY(int match_count READ match_count NOTIFY matchesChanged)
    Q_PROPERTY(int matchOrder READ matchOrder NOTIFY matchesChanged)
    Q_PROPERTY(bool isSearching READ isSearching NOTIFY matchesChanged)
    Q_PROPERTY(int replaced READ replaced NOTIFY matchesChanged)
    Q_PROPERTY(QString expressionError READ expressionError NOTIFY matchesChanged)
public:
    enum Status { NotLoaded, Loading, IsDone, Failure };
    Q_ENUM(Status)
    enum Telling { Nothing, Notification, ReadOnly, NotText, ChangedOnDisk, SaveError, CannotWrite, BackupFailed };
    Q_ENUM(Telling)

    Card(const QString &folder, const core::TabMeta &meta, QObject *parent);
    static QString newId();

    QString id() const { return fromRust(m_meta.id); }
    QString label() const;
    QString path() const { return fromRust(m_meta.path); }
    QString suggestedName() const;
    bool changed() const { return m_status == IsDone ? m_changed : m_meta.changed; }
    Status status() const { return m_status; }
    bool readOnly() const { return m_readOnly; }
    bool saving() const { return m_saving; }
    int per_mille() const { return m_procedure ? int((*m_procedure)->per_mille()) : 0; }
    int encoding() const { return int(m_meta.encoding); }
    QString encodingTitle() const;
    int line_endings() const { return int(m_meta.line_endings); }
    QString lineEndingsTitle() const;
    bool code() const { return m_syntax != core::Syntax::NoneX && m_syntax != core::Syntax::Markdown; }
    bool canUndo() const { return m_status == IsDone && isEditable() && d().can_undo(); }
    bool canRedo() const { return m_status == IsDone && isEditable() && d().can_redo(); }
    int line_count() const { return m_status == IsDone ? int(d().line_count()) : 1; }
    int line() const { return m_status == IsDone ? int(d().line_at(m_cursor)) + 1 : 1; }
    int column() const { return m_status == IsDone ? int(m_cursor - d().beginning(d().line_at(m_cursor))) + 1 : 1; }
    int chosenCount() const { return int(selectionEnd() - selectionFrom()); }
    int word_count() const { return m_wordCount; }
    Telling telling() const { return m_telling; }
    QString tellingText() const { return m_tellingText; }
    int match_count() const { return m_status == IsDone ? int(d().match_count()) : 0; }
    int matchOrder() const;
    bool isSearching() const { return m_isSearching; }
    int replaced() const { return m_replaced; }
    QString expressionError() const { return m_expressionError; }

    core::Doc &d() { return **m_doc; }
    const core::Doc &d() const { return **m_doc; }
    bool isEditable() const { return m_status == IsDone && !m_readOnly && !m_locked; }
    size_t cursor() const { return m_cursor; }
    size_t anchor() const { return m_anchor; }
    size_t selectionFrom() const { return std::min(m_cursor, m_anchor); }
    size_t selectionEnd() const { return std::max(m_cursor, m_anchor); }
    void setCursor(size_t cursor, size_t anchor, bool shouldReveal = true);
    // Replaces part of the text, cursor goes after the insert; kind as in the core
    void modify(size_t od, size_t erase, const QString &insert, int kind = 0);
    ScrollPos top;

    Q_INVOKABLE void load();
    Q_INVOKABLE void cancelLoading() { if (m_procedure) (*m_procedure)->cancel(); }
    Q_INVOKABLE void save(bool always = false);
    Q_INVOKABLE void saveAs(const QUrl &file);
    Q_INVOKABLE void back();
    Q_INVOKABLE void again();
    Q_INVOKABLE void toLine(int line);
    Q_INVOKABLE void selectAll() { setCursor(d().char_count(), 0, false); }
    Q_INVOKABLE void saveIn(int encoding);
    Q_INVOKABLE void setLineEndings(int line_endings);
    Q_INVOKABLE void readAs(int encoding);
    Q_INVOKABLE void loadFromDisk();
    Q_INVOKABLE void editAnyway();
    Q_INVOKABLE void closeTelling() { tellBox(Nothing); }
    Q_INVOKABLE void search(const QString &query, bool extent, bool whole_word, bool is_regex);
    Q_INVOKABLE void beginSearch() { m_searchFrom = selectionFrom(); }
    Q_INVOKABLE void cancelSearch();
    Q_INVOKABLE void followingMatch(bool forward);
    Q_INVOKABLE void replace(const QString &instead);
    Q_INVOKABLE void replaceAll(const QString &instead);
    Q_INVOKABLE QString chosenText() const;

    void tellBox(Telling kind, const QString &text = {});
    // Compares the file with what the tab last loaded or saved
    void checkDisk();
    core::TabMeta meta() const;
    void discardBackup();
    bool isBlankNew() const { return m_meta.path.empty() && (m_status == IsDone ? d().char_count() == 0 : !m_meta.changed && m_status != Loading); }
Q_SIGNALS:
    void descriptionChanged();
    void changedEdited();
    void statusChanged();
    void progressChanged();
    void textChanged(qulonglong fromLine);
    void cursorChanged(bool shouldReveal);
    void wordCountChanged();
    void tellingChanged();
    void matchesChanged();
    void saved();
private:
    void loadAgain(int forced, bool notify);
    void receive(core::LoadingResult &n);
    void afterChange(size_t fromLine);
    void alignDescription();
    void recognizeSyntax();
    void computeWords();
    void runSearch();
    static QString reasonAsText(const core::LoadingResult &n);
    QString errorAsText(const core::Outcome &v) const;

    QString m_folder;
    core::TabMeta m_meta;
    std::shared_ptr<rust::Box<core::Doc>> m_doc;
    std::shared_ptr<rust::Box<core::Procedure>> m_procedure;
    std::shared_ptr<rust::Box<core::Searcher>> m_searcher;
    Status m_status = NotLoaded;
    core::Syntax m_syntax = core::Syntax::NoneX;
    bool m_changed = false, m_readOnly = false, m_locked = false, m_saving = false, m_saveAgain = false, m_checkAfter = false, m_loadingFromDisk = false;
    size_t m_cursor = 0, m_anchor = 0, m_searchFrom = 0;
    int m_wordCount = 0, m_replaced = -1;
    bool m_countingWords = false, m_isSearching = false, m_searchRunning = false, m_jumpPending = false;
    Telling m_telling = Nothing;
    QUrl m_saveAsAfter;
    QString m_tellingText, m_expressionError, m_firstLine;
    QTimer m_wordsLater, m_searchLater, m_toDisk, m_progressLater;
};

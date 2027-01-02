import { joinCounts } from '../joinCounts';
import type { Messages } from './en';

export const de: Messages = {
  palette: {
    placeholder: 'Verlauf durchsuchen …',
    searchLabel: 'Zwischenablage-Verlauf durchsuchen',
    resultsLabel: 'Zwischenablage-Verlauf',
    searching: 'Suchen …',
    resultCount: (count: number): string =>
      count === 1 ? '1 Ergebnis' : `${count.toLocaleString('de')} Ergebnisse`,
    empty: 'Noch kein Verlauf.',
    emptyStates: {
      start: 'Kopieren Sie Text, um den Verlauf zu beginnen.',
      noMatches: 'Keine Einträge entsprechen dieser Suche.',
      noQuickMatches:
        'Die Schnellsuche hat nichts gefunden. Durchsuche den gesamten Verlauf, um auch ältere Einträge zu prüfen.',
      searchFullHistory: 'Gesamten Verlauf durchsuchen',
      noFullHistoryMatches: 'Kein Eintrag enthält diesen Text.',
      notInResults: 'Nicht dabei?',
      noFilterMatches: 'Keine Einträge entsprechen diesen Filtern.',
      capturePaused:
        'Die Erfassung ist pausiert. Setzen Sie sie unten fort, um neue Einträge zu speichern.',
      retry: 'Erneut versuchen',
      clearSearch: 'Suche und Filter zurücksetzen',
    },
    fallback: '(Tauri-Laufzeit nicht gestartet) Zuletzt kopierte Einträge erscheinen hier.',
    screenshotBadge: 'Screenshot',
    selectionLeftList:
      'Der ausgewählte Eintrag ist nicht mehr in der Liste, daher wurde nichts ausgeführt. Wähle erneut einen Eintrag.',
    selectionChanged:
      'Die Auswahl hat sich geändert, bevor dies ausgeführt wurde, daher wurde nichts ausgeführt. Wähle erneut aus.',
    multiSelect: {
      start: 'Mehrere auswählen',
      add: 'Auswählen',
      remove: 'Auswahl aufheben',
      order: (n) => `Nummer ${n.toLocaleString('de')} im verbundenen Text`,
      notJoined: 'Nicht im verbundenen Text',
      rangeStart: 'Bereich beginnt hier',
    },
    combine: {
      title: (n) => `${n.toLocaleString('de')} zusammenfügen`,
      result: 'Ergebnis',
      orderList: 'Listenreihenfolge',
      orderReversed: 'Umgekehrt',
      separator: 'Trennzeichen',
      separators: {
        newline: 'Neue Zeile',
        blank_line: 'Leerzeile',
        space: 'Leerzeichen',
      },
      leftOut: ({ images, files, masked, other }) =>
        `${joinCounts('de', ', ', [
          [images, '{n} Bild', '{n} Bilder'],
          [files, '{n} Dateieintrag', '{n} Dateieinträge'],
          [masked, '{n} maskierter Eintrag', '{n} maskierte Einträge'],
          [other, '{n} anderer Eintrag', '{n} andere Einträge'],
        ])} ausgelassen`,
      blocked: {
        nothing:
          'Nichts Ausgewähltes lässt sich zusammenfügen: Bilder, Dateien und maskierte Einträge werden ausgelassen.',
        tooLarge:
          'Zusammengefügt überschreiten diese Einträge die Größengrenze für einen Eintrag. Wähle weniger aus.',
      },
      changed:
        'Ein ausgewählter Eintrag wurde bearbeitet, maskiert oder gelöscht. Es wurde nichts kopiert oder eingefügt. Prüfe die Auswahl und versuche es erneut.',
      truncated: (n) =>
        `Die ersten ${n.toLocaleString('de')} Zeichen werden angezeigt; Kopieren und Einfügen fügen den ganzen Text zusammen.`,
      loading: 'Zusammengefügter Text wird geladen…',
    },
    pinnedSection: {
      title: 'Angeheftet',
      history: 'Verlauf',
      held: 'Ausgewählte angeheftete Einträge halten diesen Bereich offen. Hebe die Auswahl auf, um ihn einzuklappen.',
      capped: (count) =>
        `Die ersten ${count.toLocaleString('de')} angehefteten Einträge werden angezeigt. Suche nach den übrigen.`,
      showAll: (count) => `Alle anzeigen (${count.toLocaleString('de')} weitere)`,
    },
    resultLimit: {
      showing: (count: number): string =>
        `Die ersten ${count.toLocaleString('de')} Einträge werden angezeigt.`,
      showMore: 'Mehr anzeigen',
      loadFailed: 'Weitere Einträge konnten nicht geladen werden.',
      reached: (count: number): string =>
        `Die ersten ${count.toLocaleString('de')} Einträge werden angezeigt. Verfeinere die Suche oder nutze Filter, um ältere Einträge zu finden.`,
      allShown: (count: number): string =>
        `Alle ${count.toLocaleString('de')} Einträge werden angezeigt.`,
    },
    hints: {
      paste: 'Einfügen',
      pasteCombined: (n) =>
        n === 1 ? '1 Eintrag einfügen' : `${n.toLocaleString('de')} Einträge einfügen`,
      copyCombinedAndReturn: (n) =>
        n === 1
          ? '1 Eintrag kopieren und zurück'
          : `${n.toLocaleString('de')} Einträge kopieren und zurück`,
      copyCombined: (n) =>
        n === 1 ? '1 Eintrag kopieren' : `${n.toLocaleString('de')} Einträge kopieren`,
      actions: 'Aktionen',
      settings: 'Einstellungen',
      preview: 'Vorschau',
      keepOpen: 'Palette geöffnet lassen',
      keepOpenOn: 'Bleibt geöffnet – Esc schließt sie',
    },
    filters: {
      menuLabel: 'Filter',
      menuActive: (n) => `Filter (${n} aktiv)`,
      today: 'Heute',
      yesterday: 'Gestern',
      last7days: 'Letzte 7 Tage',
      last30days: 'Letzte 30 Tage',
      pinned: 'Angeheftet',
      kindText: 'Text',
      kindUrl: 'URL',
      kindCode: 'Code',
      kindImage: 'Bild',
      kindFiles: 'Dateien',
      dateGroup: 'Datum',
      typeGroup: 'Typ',
      sourceGroup: 'Quell-App',
      allApps: 'Alle Apps',
      backToFilters: 'Zurück zu den Filtern',
      searchApps: 'Apps durchsuchen',
      noAppMatches: 'Keine passenden Apps',
      appliedLabel: 'Aktive Filter',
      remove: (label) => `Filter entfernen: ${label}`,
      clearAll: 'Alle entfernen',
      retained: 'Vom letzten Mal übernommen',
    },
    clearHistory: {
      title: 'Verlauf löschen?',
      description: 'Alle nicht angehefteten Einträge werden gelöscht.',
      pinnedKept: 'Angeheftete Einträge bleiben erhalten.',
      undoWarning: 'Das lässt sich nicht rückgängig machen.',
      cancel: 'Abbrechen',
      confirm: 'Verlauf löschen',
      failed: 'Der Verlauf konnte nicht gelöscht werden.',
    },
    fileList: {
      more: (overflow) => `+${overflow.toLocaleString('de')}`,
      locations: (count) => (count === 1 ? '1 Ort' : `${count.toLocaleString('de')} Orte`),
      rowAria: ({ total, names, location }) => {
        const head = total === 1 ? names : `${total.toLocaleString('de')} Dateien: ${names}`;
        return location ? `${head}, in ${location}` : head;
      },
    },
  },
  privacyOutcome: {
    secret: {
      label: 'Maskiert',
      description:
        'Enthält ein Geheimnis: Die Vorschau maskiert es, und Löschen entfernt den Eintrag sofort endgültig.',
    },
    private: {
      label: 'Privat',
      description:
        'Als privat behandelt: Die Vorschau ist maskiert, Bilder erhalten keine Miniatur.',
    },
    blocked: {
      label: 'Verborgen',
      description:
        'Durch eine Datenschutzregel blockiert: Der Inhalt ist verborgen und kann nicht eingefügt werden.',
    },
  },
  rankReason: {
    name: 'Name',
    exact: 'Exakt',
    prefix: 'Präfix',
    substring: 'Treffer',
    fullText: 'Volltext',
    fuzzy: 'Unscharf',
    semantic: 'Semantisch',
    recent: 'Kürzlich',
    frequent: 'Häufig',
    pinned: 'Angeheftet',
  },
  preview: {
    copy: 'Kopieren',
    copied: 'Kopiert',
    empty: 'Eintrag auswählen, um eine Vorschau anzuzeigen.',
    loading: 'Vorschau wird geladen …',
    retry: 'Erneut versuchen',
    matches: {
      label: 'Suchtreffer',
      count: (count: number): string =>
        count === 1 ? '1 Treffer' : `${count.toLocaleString('de')} Treffer`,
      position: (current: number, total: number): string =>
        `${current.toLocaleString('de')} / ${total.toLocaleString('de')}`,
      previous: 'Vorheriger Treffer',
      next: 'Nächster Treffer',
    },
    selectedCharacters: (n) =>
      n === 1 ? '1 Zeichen ausgewählt' : `${n.toLocaleString('de')} Zeichen ausgewählt`,
    details: 'Details',
    truncated: 'Vorschau gekürzt.',
    truncation: {
      headOnly: ({ shown, total }: { shown: string; total: string }): string =>
        `Erste ${shown} von ${total} angezeigt.`,
      headAndTail: ({ elided }: { elided: string }): string =>
        `Anfang und Ende werden angezeigt; ${elided} in der Mitte ausgelassen.`,
      elidedMatch: 'Ein Suchtreffer liegt im ausgelassenen Mittelteil.',
      expand: 'Vollständigen Inhalt anzeigen',
      expanding: 'Vollständiger Inhalt wird geladen …',
    },
    fields: {
      id: 'ID',
      sensitivity: 'Sensibilität',
      source: 'Quelle',
      size: 'Größe',
      rank: 'Rang',
      match: 'Treffer',
    },
    additionalData: 'Weitere Daten in der Zwischenablage',
    clipboardCategory: { image: 'Bild', text: 'Text', files: 'Dateien' },
    none: '—',
    summary: {
      lines: (count: number): string =>
        count === 1 ? '1 Zeile' : `${count.toLocaleString('de')} Zeilen`,
      image: ({
        dimensions,
        format,
        bytes,
      }: {
        dimensions: string | null;
        format: string | null;
        bytes: string;
      }): string => [dimensions, format, bytes].filter((p): p is string => !!p).join(' · '),
    },
    image: {
      loading: 'Bild wird geladen …',
      unavailable: 'Bild nicht verfügbar.',
      alt: 'Bildvorschau aus der Zwischenablage',
      recognizedText: 'Text im Bild',
    },
    fileList: {
      summary: (shown: number, total: number): string =>
        total === shown
          ? total === 1
            ? '1 Datei'
            : `${total.toLocaleString('de')} Dateien`
          : `${shown.toLocaleString('de')} / ${total.toLocaleString('de')} Dateien`,
      moreFiles: (count: number): string =>
        count === 1 ? '+1 weitere Datei' : `+${count.toLocaleString('de')} weitere Dateien`,
      inFolder: (prefix: string): string => `in ${prefix}`,
      location: 'Ort',
      fileRowAria: ({ name, location }: { name: string; location: string | null }): string =>
        location ? `${name}, in ${location}` : name,
      thumbnailAlt: 'Beigefügtes Bild',
    },
    url: {
      punycodeBadge: 'Punycode',
      punycodeBadgeTitle: ({ ascii }: { ascii: string }): string =>
        `IDN-Hostname. ASCII-Form: ${ascii}`,
      openHint: 'Mit Enter öffnen',
      confirmTitle: 'Diesen Link öffnen?',
      confirmDescription: 'Der Link wird im Standardbrowser geöffnet.',
      confirmHostLabel: 'Website',
      confirm: 'Öffnen',
      cancel: 'Abbrechen',
      openFailed: 'URL konnte nicht geöffnet werden.',
    },
  },
  status: {
    captureOn: 'Erfassung aktiv',
    capturePaused: 'Erfassung pausiert',
    entryCount: (n: number): string =>
      n === 1 ? '1 Eintrag angezeigt' : `${n.toLocaleString('de')} Einträge angezeigt`,
    entryCountShort: (n) => n.toLocaleString('de'),
    selectedCount: (n: number): string =>
      n === 1 ? '1 ausgewählt' : `${n.toLocaleString('de')} ausgewählt`,
    fullHistorySearch: 'Suche im gesamten Verlauf',
    combinedCopyHint: 'Die kopierten Zeilen werden verbunden und als neuer Eintrag gespeichert',
    clearSelection: 'Auswahl aufheben',
    selectionLimit: (n) => `Höchstens ${n.toLocaleString('de')} Einträge gleichzeitig auswählbar`,
    selectionCleared: 'Auswahl aufgehoben',
    autoPasteOff: 'Automatisches Einfügen aus — noch nicht erlaubt',
    autoPasteOffShort: '⚠ Auto-Einfügen aus',
    autoPasteOffAria:
      'Automatisches Einfügen aus: in den Systemeinstellungen erlauben. Automatisches Einfügen einrichten.',
    pasteDiagnostics: {
      label: '⚠ Auto-Einfügen fehlgeschlagen',
      toolFallback: 'das Einfüge-Tool',
      notice: {
        copiedNotPasted: 'Kopiert, aber nicht eingefügt',
        nothingPasted: 'Es wurde nichts eingefügt',
      },
      hint: {
        accessibilityMissing:
          'Automatisches Einfügen braucht eine Erlaubnis in den Systemeinstellungen. Kopiert — bitte manuell einfügen.',
        toolMissing: ({ tool }) =>
          `Auto-Einfügen fehlgeschlagen: ${tool} ist nicht installiert. Kopiert — ${tool} installieren oder manuell einfügen.`,
        timeout:
          'Auto-Einfügen hat das Zeitlimit überschritten — der Compositor ist evtl. beschäftigt. Kopiert — manuell einfügen oder erneut versuchen.',
        synthUnsupported:
          'Auto-Einfügen ist auf dieser Plattform nicht verfügbar. Kopiert — manuell einfügen.',
        previousAppLost:
          'Auto-Einfügen übersprungen: Quell-App konnte nicht reaktiviert werden. Kopiert — manuell einfügen.',
        clipboardChanged:
          'Automatisches Einfügen abgebrochen: Die Zwischenablage hat sich nach dem Kopieren geändert, es wurde nichts eingefügt. Kopiere erneut.',
        targetNotAllowed:
          'Nicht eingefügt: Automatisches Einfügen ist in dieser App nicht erlaubt. Kopiert — drücken Sie ⌘V oder fügen Sie die App in den Systemeinstellungen hinzu.',
        unknown: 'Auto-Einfügen fehlgeschlagen. Kopiert — manuell einfügen.',
      },
    },
    captureSkipped: {
      label: '⚠ Kopie nicht gespeichert',
      otp: 'Die letzte Kopie sah wie ein Einmalcode aus und wurde nicht gespeichert.',
      secret: 'Die letzte Kopie wurde als vertraulich eingestuft und nicht gespeichert.',
      passwordManagerExtension:
        'Die letzte Kopie stammte aus einer Passwortmanager-Browsererweiterung und wurde nicht gespeichert.',
    },
  },
  actionMenu: {
    title: 'Schnellaktionen',
    close: 'Schließen',
    back: 'Zurück zu den Aktionen',
    original: 'Original',
    originalPartial: 'Teilweise angezeigt',
    actions: {
      SummarizeFirstSentence: 'Zusammenfassen (erster Satz)',
      FormatJson: 'JSON formatieren',
      ExtractTasks: 'Aufgaben extrahieren',
      RedactSecrets: 'Geheimnisse maskieren',
    },
    aiActions: {
      Summarize: 'Zusammenfassen',
      Translate: 'Übersetzen',
      Rewrite: 'Umformulieren',
      FormatMarkdown: 'Als Markdown formatieren',
      ExtractTasks: 'Aufgaben ordnen',
      ExplainCode: 'Code erklären',
    },
    translateTo: 'Übersetzen in',
    translationLanguageMissing:
      'Eine für diese Übersetzung nötige Sprache fehlt in macOS. Lade sie unter Systemeinstellungen → Allgemein → Sprache & Region → Übersetzungssprachen.',
    aiBadge: 'KI',
    aiCancel: 'Abbrechen',
    aiUnavailable: 'KI-Aktionen sind derzeit nicht verfügbar.',
    aiChecking: 'Verfügbarkeit der KI-Aktionen wird geprüft …',
    aiDisabled: 'KI-Aktionen sind in den Einstellungen deaktiviert.',
    aiPreparing: 'Das On-Device-Modell wird noch vorbereitet. Versuche es gleich noch einmal.',
    aiLanguageUnsupported: 'KI-Aktionen unterstützen diese Sprache noch nicht.',
    notApplicable: {
      image: 'Aktionen sind für Bilder nicht verfügbar.',
      fileList: 'Aktionen sind für Dateien nicht verfügbar.',
      url: 'Diese Aktion ist für URLs nicht verfügbar.',
    },
    aiRemediation: {
      'ai.unavailable.apple_intelligence_not_enabled':
        'Aktiviere Apple Intelligence in den Systemeinstellungen, um KI-Aktionen zu nutzen.',
      'ai.unavailable.device_not_eligible':
        'Dieser Mac ist nicht für Apple Intelligence geeignet (Apple Silicon erforderlich).',
      'ai.unavailable.model_not_ready':
        'Das geräteseitige Modell wird noch geladen. Bitte versuche es bald erneut.',
      'ai.unavailable.asset_missing':
        'Ein erforderliches geräteseitiges Asset ist nicht verfügbar.',
      'ai.unavailable.rate_limited':
        'Das geräteseitige Modell ist ausgelastet. Bitte versuche es bald erneut.',
    },
    tauriRequired: 'Schnellaktionen erfordern die Tauri-Laufzeit.',
    generating: 'Wird generiert…',
    working: 'Wird ausgeführt…',
    done: 'Fertig',
    resultTitle: 'Ergebnis',
    copyResult: 'Kopieren',
    copyFailed: 'Das Ergebnis konnte nicht kopiert werden.',
    saveFailed: 'Das Ergebnis konnte nicht gespeichert werden.',
    copied: 'Kopiert',
    saveResult: 'Als neuen Eintrag speichern',
    saved: 'Gespeichert',
    previousResult: 'Vorheriges Ergebnis',
    pasteResult: 'Einfügen',
    pasteFailed: 'Das Ergebnis konnte nicht eingefügt werden.',
    nameEntry: 'Benennen…',
    editText: 'Text bearbeiten',
    extractText: 'Text erkennen',
    notReadable: 'Maskierte Bilder werden nicht gelesen.',
    noTextFound: 'In diesem Bild wurde kein Text gefunden.',
    imageOnly: 'Text lässt sich nur aus Bildern erkennen.',
    notEditable: 'Maskierte Einträge können nicht bearbeitet werden.',
    editResult: 'Bearbeiten',
    editorLabel: 'Bearbeitbarer Ergebnistext',
    updateEntry: 'Eintrag aktualisieren',
    updated: 'Aktualisiert',
    updateFailed: 'Eintrag konnte nicht aktualisiert werden:',
    updateChanged:
      'Er wurde inzwischen geändert. Speichere deinen Text als neuen Eintrag, oder öffne den Editor erneut, um vom aktuellen Text auszugehen.',
    fillTemplate: 'Felder ausfüllen…',
    fillForm: {
      title: 'Felder ausfüllen',
      hint: 'Jedes {{Feld}} wird einmal abgefragt und überall eingesetzt, wo es vorkommt. Die Anheftung bleibt unverändert, der ausgefüllte Text wird nicht gespeichert.',
      fill: 'Ausfüllen',
      cancel: 'Abbrechen',
      noFields: 'Diese Anheftung enthält keine {{Feld}}-Platzhalter.',
      tooLarge: 'Der ausgefüllte Text überschreitet die Größengrenze für Einträge.',
      tooManyFields: (n) => `Diese Anheftung hat mehr als ${n} verschiedene Felder.`,
    },
    nameForm: {
      title: 'Diesen Eintrag benennen',
      name: 'Name',
      aliases: 'Auch gefunden über',
      aliasesHint: 'Begriffe mit Kommas trennen.',
      save: 'Name speichern',
      remove: 'Name entfernen',
      cancel: 'Abbrechen',
      pinNote: 'Ein benannter Eintrag wird auch angeheftet.',
    },
  },
  pastePicker: {
    pasteTitle: 'Einfügen als',
    copyTitle: 'Kopieren als',
    noAlternative: 'Kein anderes Format',
    optionsFailed: 'Formate nicht ladbar',
    keepOriginal: 'Originalformat behalten',
    categories: {
      files: 'Dateien',
      image: 'Bild',
      plainText: 'Nur Text',
      html: 'Formatierter Text',
      richText: 'Formatierter Text',
    },
    descriptions: {
      original: 'Behält alle Formate der Kopie',
      files: 'Die Dateien selbst, wie aus dem Dateimanager',
      image: 'Das Bild, für Bildbearbeitung und Chats',
      plainText: 'Nur Text, ohne Schriften, Links oder Layout',
      html: 'Behält Links, Fettschrift und Listen',
      richText: 'Behält Schriften und Stile, für Textverarbeitungen',
    },
    keys: {
      select: 'Auswählen',
      paste: 'Einfügen',
      copy: 'Kopieren',
      cancel: 'Abbrechen',
    },
  },
  contextMenu: {
    label: 'Eintragsaktionen',
    paste: 'Einfügen',
    copy: 'Kopieren',
    pasteAs: 'Einfügen als…',
    copyAndReturn: 'Kopieren und zurück',
    copyAs: 'Kopieren als…',
    pin: 'Anheften',
    unpin: 'Lösen',
    addToSelection: 'Auswählen',
    removeFromSelection: 'Auswahl aufheben',
    clearSelection: 'Auswahl aufheben',
    deleteCount: (n) => `Löschen (${n.toLocaleString('de')})`,
    actions: 'Aktionen…',
    delete: 'Löschen',
  },
  settings: {
    title: 'Einstellungen',
    backToPalette: 'Zurück zur Palette',
    loading: 'Wird geladen …',
    statusSaving: 'Wird gespeichert …',
    statusError: 'Änderungen nicht gespeichert ({error})',
    tauriRequired: 'Zum Speichern der Einstellungen wird die Tauri-Laufzeit benötigt.',
    moreInfo: 'Mehr erfahren',
    unitMib: 'MiB',
    tabs: {
      general: 'Allgemein',
      appearance: 'Darstellung',
      shortcuts: 'Tastenkürzel',
      privacy: 'Datenschutz',
      ai: 'KI',
      cli: 'CLI',
      advanced: 'Erweitert',
    },
    nav: {
      label: 'Einstellungsseiten',
      pageSelect: 'Seite',
    },
    general: {
      recordingSection: 'Verlauf und Einfügen',
      startupSection: 'Start und Anzeige',
      autoPastePermissionNeeded:
        'Zum Verwenden in den Systemeinstellungen erlauben. Kopieren funktioniert auch ohne.',
      autoPastePermissionGrant: 'Erlauben …',
      autoPastePermissionUnknown: 'Die Berechtigung konnte nicht geprüft werden.',
      autoPasteLimited:
        'Automatisches Einfügen funktioniert in Apps mit „Immer“. Apps mit „Erst fragen“ erhalten nur eine Kopie.',
      autoPasteChangeApps: 'Apps ändern …',
      autoPastePermissionRecheck: 'Erneut prüfen',
      autoPasteToolNeeded:
        'Automatisches Einfügen unter Wayland nutzt das Hilfsprogramm wtype. Installiere es mit deinem Paketmanager.',
    },
    shortcuts: {
      openPaletteSection: 'Palette öffnen',
    },
    advanced: {
      pasteSection: 'Einfügen',
    },
    ai: {
      enabled: 'KI-Aktionen',
      enabledHelp: 'Fasst kopierten Text zusammen, übersetzt ihn oder schreibt ihn um.',
      usage: {
        label: 'So geht’s',
        open: (keys) =>
          `Wähle einen Text im Verlauf und öffne die Aktionen mit ${keys} oder per Rechtsklick.`,
        openByMenu: (menu) =>
          `Klicke mit der rechten Maustaste auf einen Text im Verlauf und wähle „${menu}“.`,
        actions: {
          Summarize: 'einen langen Text kürzen',
          Translate: 'in eine andere Sprache übertragen',
          Rewrite: 'die Formulierung verbessern',
        },
      },
      dataHandling: {
        label: 'Umgang mit deinen Daten',
        items: [
          'Die KI läuft auf diesem Mac.',
          'Kopierter Text wird nirgendwohin gesendet.',
          'Benötigte Modelle und Sprachdaten werden von Apple geladen.',
          'Beim Übersetzen können Nutzungsdaten ohne den Text an Apple gehen.',
        ],
      },
      otherSection: 'Weiteres',
      advanced: 'Erweiterte Einstellungen',
      allowStreaming: 'Ergebnisse beim Erzeugen streamen',
      allowStreamingHelp:
        'Teilausgabe anzeigen, während das Modell schreibt. Ausschalten, um nur das Endergebnis zu zeigen.',
      semanticIndex: 'Index für die Suche nach Bedeutung',
      semanticIndexHelp: 'Wird noch von keiner Suche verwendet. Es wird nur der Index erstellt.',
      semanticIndexStorage:
        'Speichert auf diesem Gerät aus deinen Einträgen berechnete Zahlenwerte in der lokalen Datenbank. Ausschalten stoppt den Aufbau; bereits Erstelltes bleibt.',
      semanticIndexAcPowerOnly: 'Nur bei Netzstrom erstellen',
      semanticIndexAcPowerOnlyHelp: 'Wartet im Akkubetrieb, um Strom zu sparen.',
      imageTextIndex: 'Text in Bildern durchsuchen',
      imageTextIndexHelp: 'Findet Bildschirmfotos im Verlauf anhand des Textes darin.',
      imageTextIndexDetails: (extract) => [
        'Unabhängig von KI-Aktionen. Der Text wird auf diesem Mac erkannt.',
        'Vertraulich wirkender Text wird maskiert gespeichert und sein Bild verborgen.',
        'Beim Ausschalten wird der erkannte Text gelöscht; die Bilder bleiben.',
        `„${extract}“ in den Aktionen eines Bildes funktioniert in jedem Fall.`,
      ],
      semanticIndexRebuild: 'Index neu aufbauen',
      semanticIndexStatus: 'Indexstatus',
      semanticIndexProgress: ({ percent, indexed, total, pending }) =>
        `${percent} % (${indexed.toLocaleString('de')} / ${total.toLocaleString('de')}, noch ${pending.toLocaleString('de')})`,
      semanticIndexStateReady: 'Aktuell',
      semanticIndexStateIndexing: 'Wird indiziert …',
      semanticIndexStatePaused: 'Wartet auf Netzstrom',
      semanticIndexStateUnavailable:
        'Erstellen derzeit nicht möglich. Das Modell auf dem Gerät fehlt eventuell oder wird noch geladen.',
      semanticIndexStateUnsupported: 'Auf diesem Gerät nicht unterstützt',
      textActions: 'Zusammenfassen und umschreiben',
      textActionsHelp: 'Aktiviere Apple Intelligence in den Systemeinstellungen.',
      statusAvailable: 'Verfügbar',
      statusSupported: 'Unterstützt',
      statusUnavailable: 'Nicht verfügbar',
      statusUnsupported: 'Auf diesem Mac nicht unterstützt',
      statusNeedsSetup: 'Einrichtung nötig',
      statusDisabled: 'Aus',
      statusChecking: 'Wird geprüft …',
      statusUnknown: 'Konnte nicht geprüft werden',
    },
    capture: {
      captureKinds: 'Erfassungsarten',
      captureKindsHelp: 'Abgewählte Arten werden nicht gespeichert.',
      captureKindOptions: {
        text: 'Text',
        url: 'URL',
        code: 'Code',
        image: 'Bild',
        fileList: 'Dateien',
        richText: 'Formatierter Text',
        unknown: 'Unbekannt',
      },
      enabled: 'Verlauf aufzeichnen',
      autoPaste: 'Automatisch einfügen',
      autoPasteHelp: 'Fügt das gewählte Element in die zuletzt benutzte App ein.',
      pasteFormatDefault: 'Standard-Einfügeformat',
      pasteFormatOptions: {
        preserve: 'Format beibehalten',
        plain_text: 'Nur Text',
      },
      hotkey: 'Globaler Hotkey',
    },
    retention: {
      maxCount: 'Höchstzahl',
      section: 'Verlauf begrenzen',
      sectionHelp:
        'Was ein Limit überschreitet, wird vom ältesten an gelöscht, auch bereits Gespeichertes. Angeheftetes bleibt immer.',
      maxDays: 'Aufbewahrung (Tage)',
      maxDaysPlaceholder: '0 = unbegrenzt',
      maxDaysHelp: '0 = ohne Ablauf',
      maxTotalBytes: 'Gesamtspeicherlimit',
      maxTotalBytesPlaceholder: '0 = unbegrenzt',
      maxTotalBytesHelp: '0 = kein Limit. Angeheftetes zählt nicht mit.',
      pasteDelayMs: 'Einfügeverzögerung (ms)',
    },
    privacy: {
      appDenylistPatterns: 'Auszuschließende Apps',
      appDenylistPatternsExample: 'Beispiel: Slack oder com.example.app',
      regexDenylist: 'Auszuschließende Muster',
      regexDenylistExample: 'Beispiel: INTERNAL-\\d+',
      exclusionNone: 'Keine',
      exclusionCount: (count) =>
        count === 1 ? '1 Eintrag' : `${count.toLocaleString('de')} Einträge`,
      exclusionErrors: (count) => `${count.toLocaleString('de')} Fehler`,
      exclusionEdit: 'Bearbeiten',
      exclusionDone: 'Fertig',
      secretHandling: 'Wenn etwas erkannt wird',
      secretHandlingOptions: {
        block: 'Nicht speichern',
        store_redacted: 'Maskiert speichern (Standard)',
        store_full: 'Unverändert speichern',
      },
      secretHandlingDescriptions: {
        block: 'Der ganze Eintrag kommt nicht in den Verlauf.',
        store_redacted:
          'Speichert den Eintrag mit maskierter Fundstelle. Bleibt sonst nichts übrig, wird er nicht gespeichert.',
        store_full: 'Speichert das Original und maskiert es in Liste und Vorschau.',
      },
      secretDetection: {
        label: 'Was erkannt wird',
        items: [
          'API-Schlüssel und Zugriffstoken (AWS, GitHub)',
          'Angaben mit Passwort, Token oder Schlüssel (password=…, api_key: …)',
          'Anmeldetoken (JWT)',
          'Private Schlüssel (PEM, PuTTY)',
          'Kreditkartennummern',
        ],
        note: 'Nicht alle sensiblen Informationen lassen sich erkennen. Einzelne Passwörter, Namen, Adressen, Telefonnummern und E-Mail-Adressen werden nicht erkannt.',
        images:
          'Wird etwas im Text eines Bildes gefunden, bleibt das Bild bei jeder Auswahl erhalten, wird aber verborgen.',
      },
      secretExamples: {
        label: 'An einem Beispiel vergleichen',
        copied: 'Kopiert (erfunden):',
        option: 'Auswahl',
        stored: 'Bleibt im Verlauf',
        nothing: 'Nichts',
        maskedOnScreen: 'in der Anzeige maskiert',
        note: 'Der Verlauf wird bei keiner Auswahl verschlüsselt.',
      },
      appDenylistPasswordManagers: 'Passwortmanager blockieren',
      appDenylistPasswordManagersHelp:
        'Verwirft Erfassungen aus den mitgelieferten Passwortmanagern (1Password, Bitwarden, KeePassXC, Apple Passwords) anhand exakter App-Identifier. Die Preset-Einträge sind fest und nicht editierbar. Empfohlen — lass die Option an, sofern du nicht aktiv aus einem Passwortmanager über die Zwischenablage einfügen musst. Unter macOS werden auch Kopien aus den Chrome-Erweiterungen von 1Password, Bitwarden und LastPass verworfen, wenn der Browser sie als Quelle ausweist.',
      appDenylistPresetLoading: 'Liste der Passwort-Manager wird geladen …',
      appDenylistPresetFailed:
        'Die Liste der Passwort-Manager konnte nicht geladen werden, daher lässt sich dieser Schutz noch nicht einschalten.',
      appDenylistPresetRetry: 'Erneut versuchen',
      appDenylistPatternsHelp:
        'Ein Teilstring pro Zeile — Erfassungen werden verworfen, wenn Quell-App-Name, Bundle-ID oder Programmpfad einen Eintrag enthält (case-insensitiv). Nutze diese Liste für Apps außerhalb des Presets, z. B. Dashlane, LastPass oder interne Tools.',
      appDenylistUnsupported:
        'Deine Desktop-Sitzung legt die Vordergrund-App nicht offen, daher würde App-spezifisches Blockieren stillschweigend nichts treffen. Nutze stattdessen „Auszuschließende Muster“ unten oder „Erfassungsarten“ unter „Allgemein“, um Erfassungen einzuschränken.',
      regexDenylistHelp:
        'Ein Muster pro Zeile (z. B. INTERNAL-\\d+). Treffer landen nicht im Verlauf. Jedes Muster sollte unter 256 Byte (UTF-8) lang sein und maximal 3 Ebenen unmaskierter ( )-Klammern enthalten – komplexe Regeln bitte auf mehrere Zeilen aufteilen, statt Gruppen zu verschachteln.',
      otpDetection: 'Einmalcodes erkennen',
      otpDetectionHelp:
        'Behandelt einen Eintrag, der nur aus 6 bis 8 Ziffern besteht, als Einmalcode und speichert ihn nie, unabhängig von der Auswahl unten für sensible Informationen.',
      storeFullWarning:
        'Geheimnisse werden unverschlüsselt gespeichert, so wie sie kopiert wurden. Wer deine Dateien oder deren Backups lesen kann, kann auch sie lesen.',
      storeFullConfirm: {
        title: 'Geheimnisse im Klartext speichern?',
        body: 'API-Schlüssel, Tokens und private Schlüssel werden ohne Maskierung und Verschlüsselung so gespeichert, wie sie kopiert wurden.',
        risk: 'Die Datenbank ist nicht verschlüsselt. Wer das Datenverzeichnis oder dessen Backups lesen kann, kann die Originalwerte wiederherstellen.',
        cancel: 'Abbrechen',
        confirm: 'Im Klartext speichern',
      },
      permanentDeleteOnDelete: 'Gelöschte Einträge sofort von der Festplatte entfernen',
      permanentDeleteOnDeleteHelp:
        'Wenn aktiviert, wird ein Eintrag beim Löschen sofort von der Festplatte entfernt. Andernfalls verschwindet ein gelöschter Eintrag sofort aus der Liste, wird aber erst etwas später bei der regelmäßigen Bereinigung von der Festplatte entfernt. Secret-Einträge werden immer sofort entfernt. Kopien in Backups bleiben davon unberührt.',
      purgeDeletedRunning: 'Wird entfernt…',
      purgeDeletedDone: '{count} gelöschte Einträge von der Festplatte entfernt.',
      cloudSyncTitle: 'Datenordner liegt in einem synchronisierten Ordner',
      cloudSyncBody: (provider) =>
        `Dein Zwischenablageverlauf wird unverschlüsselt in ${provider} gespeichert, daher kann der Sync-Client deinen gesamten Verlauf in die Cloud hochladen. Verschiebe den Datenordner aus dem synchronisierten Ordner (oder schließe ihn von der Synchronisierung aus) und aktiviere die Festplattenverschlüsselung.`,
      cloudSyncPath: 'Speicherort',
      regexDenylistAutosaveHint:
        'Sobald die markierten Regex-Fehler behoben sind, wird automatisch gespeichert.',
      regexErrors: {
        lineLabel: 'Zeile {line}:',
        tooLong:
          'zu lang ({bytes} Bytes > {limit}). Teilen Sie das Muster auf mehrere Zeilen auf oder entfernen Sie nicht benötigte Alternativen.',
        tooNested:
          'Klammerverschachtelung {depth} überschreitet das Limit von {limit}. Flachen Sie die Gruppen ab (z. B. einmal (?: … ) verwenden) oder teilen Sie das Muster auf.',
        invalidSyntax:
          'ungültige Regex-Syntax: {error}. Maskieren Sie wörtliche Metazeichen mit \\\\ oder schreiben Sie das Muster um.',
        empty: 'leerer Eintrag – entfernen Sie die leere Zeile oder schreiben Sie ein Muster.',
      },
      exclusionSection: 'Was nicht aufgezeichnet wird',
      sensitiveSection: 'Umgang mit sensiblen Informationen',
      sensitiveSectionHelp:
        'Erkennt Informationen in bekannten Formaten, etwa API-Schlüssel, Passwortangaben, private Schlüssel und Kreditkartennummern.',
      exclusionSectionHelp:
        'Gilt für neue Kopien. Bereits gespeicherte Einträge bleiben, bis du sie löschst.',
      deletionSection: 'Verlauf löschen',
      deletionSectionHelp:
        'Gelöschte Einträge verschwinden sofort aus der Liste. Einträge mit Geheimnissen werden auch sofort vom Datenträger entfernt, die übrigen etwas später, sofern du unten nichts anderes wählst.',
      purgeDeletedLabel: 'Gelöschte Elemente vom Datenträger entfernen',
      purgeDeletedButton: 'Jetzt entfernen',
      appDenylistPatternsShort: 'Pro Zeile ein App-Name, eine Bundle-ID oder ein Pfadteil.',
      regexDenylistShort:
        'Ein regulärer Ausdruck pro Zeile. Passende Inhalte werden nicht gespeichert.',
    },
    cli: {
      ipcEnabled: 'Verbindungen von der CLI erlauben',
      install: {
        legend: 'Kommandozeilen-Tool',
        help: 'Installiere das mitgelieferte `nagori`-Kommandozeilen-Tool nach ~/.local/bin, um den Verlauf vom Terminal aus zu durchsuchen und einzufügen.',
        button: 'nagori-CLI installieren',
        reinstall: 'Neu installieren',
        installing: 'Wird installiert…',
        statusInstalled: 'nagori ist unter {path} verknüpft.',
        statusNotInstalled: 'Das nagori-Kommandozeilen-Tool ist noch nicht installiert.',
        installed: 'nagori wurde nach {path} installiert.',
        installedNeedsPath:
          'nagori wurde nach {path} installiert. Füge das untenstehende Verzeichnis zu deinem PATH hinzu, um es zu nutzen.',
        notOnPath:
          '{dir} ist noch nicht in deinem PATH. Füge diese Zeile zu deinem Shell-Profil hinzu (z. B. ~/.zshrc) und öffne ein neues Terminal:',
        pathExport: 'export PATH="$HOME/.local/bin:$PATH"',
        unavailable:
          'Das mitgelieferte CLI ist nur in der paketierten App enthalten, nicht in Entwicklungs-Builds.',
        unsupported:
          'Die Ein-Klick-Installation ist auf dieser Plattform nicht verfügbar. Kopiere die mitgelieferte nagori-Datei in ein Verzeichnis in deinem PATH.',
      },
    },
    appearance: {
      paletteSection: 'Palette',
      locale: 'Sprache',
      theme: 'Erscheinungsbild',
      themeOptions: {
        system: 'System',
        light: 'Hell',
        dark: 'Dunkel',
      },
      recentOrder: 'Verlaufsreihenfolge',
      recentOrderOptions: {
        by_recency: 'Neueste zuerst',
        by_use_count: 'Häufigste zuerst',
      },
    },
    integration: {
      autoLaunch: 'Bei Anmeldung starten',
      menuBar: 'Tray-Symbol anzeigen',
      menuBarMacos: 'In der Menüleiste anzeigen',
      menuBarRequired:
        'Derzeit kann kein globales Tastenkürzel die Palette öffnen, daher bleibt das Tray-Symbol als Weg zurück zu Nagori sichtbar. Lege ein funktionierendes Tastenkürzel fest, um es auszublenden.',
      clearOnQuit: 'Nicht angeheftete Einträge beim Beenden löschen',
      clearOnQuitHelp:
        'Beim Beenden werden alle nicht angehefteten Einträge entfernt. Angeheftete Einträge bleiben erhalten.',
    },
    display: {
      rowCount: 'Sichtbare Zeilen',
      rowCountHelp: 'Maximale Anzahl an Ergebniszeilen vor dem Scrollen (3–20).',
      palettePosition: 'Wo die Palette öffnet',
      palettePositionHelp:
        'Am Zeiger liegt der neueste Eintrag unter der Maus; die Bildschirmmitte ist jedes Mal derselbe Ort; die zuletzt verschobene Position öffnet die Palette dort, wohin Sie sie auf diesem Bildschirm zuletzt gezogen haben.',
      palettePositionOptions: {
        center: 'Bildschirmmitte',
        pointer: 'Am Mauszeiger',
        last: 'Zuletzt verschobene Position',
      },
      paletteLayout: 'Palettenlayout',
      paletteLayoutCompactNote:
        'Bei kurzem Verweilen auf einer Zeile erscheint die Vorschau neben der Liste.',
      paletteLayoutOptions: {
        split: 'Standard',
        compact: 'Kompakt',
      },
    },
    hotkeys: {
      paletteHeading: 'Paletten-Tastenkürzel',
      secondaryHeading: 'Globale Tastenkürzel',
      secondaryHelp: 'Funktionieren, ohne die Palette zu öffnen.',
      placeholder: 'Tastenkürzel festlegen',
      recordingHint: 'Tastenkürzel drücken…',
      recordingCancelHint: 'Esc zum Abbrechen',
      clearAriaLabel: 'Tastenkürzel löschen',
      defaultMarker: 'Standard',
      notSet: 'Nicht festgelegt',
      off: 'Aus',
      reset: 'Zurücksetzen',
      fieldAriaLabel: 'Tastenkürzel für {action}',
      restoreDefault: 'Standard für {action} wiederherstellen',
      removeShortcut: 'Tastenkürzel für {action} entfernen',
      disableShortcut: '{action} deaktivieren',
      conflict: '{key} wird bereits für „{action}“ verwendet.',
      typingKey:
        '{key} allein tippt in das Suchfeld. Kombinieren Sie die Taste mit einer Sondertaste.',
      paletteActions: {
        'select-next': 'Nächstes Element (Zusatztaste)',
        'select-previous': 'Vorheriges Element (Zusatztaste)',
        pin: 'Element anheften/lösen',
        'keep-open': 'Palette geöffnet lassen',
        'open-actions': 'Schnellaktionen öffnen/schließen',
        'multi-select': 'Zur Auswahl hinzufügen/entfernen',
        delete: 'Eintrag löschen',
        'paste-as-plain': 'Einfügen als …',
        'copy-without-paste': 'In Zwischenablage kopieren',
        clear: 'Suche löschen',
        'open-preview': 'Erweiterte Vorschau umschalten',
      },
      copyAsAction: 'Kopieren als …',
      secondaryActions: {
        'repaste-last': 'Letzten Eintrag erneut einfügen',
      },
    },
    updates: {
      legend: 'Updates',
      currentVersion: 'Aktuelle Version',
      currentVersionUnavailable: 'Nicht verfügbar',
      autoCheck: 'Automatisch nach Updates suchen',
      channel: 'Kanal',
      checkNow: 'Jetzt prüfen',
      checking: 'Wird geprüft …',
      upToDate: 'Sie verwenden die neueste Version.',
      available: 'Update verfügbar: {version}',
      availableManual:
        'Update verfügbar: {version}. Die Installationsart unterstützt kein In-place-Update — bitte den neuen Build von GitHub herunterladen.',
      viewRelease: 'Release anzeigen',
      downloadManual: 'Von GitHub herunterladen',
      installAndRestart: 'Installieren und neu starten',
      installHelp:
        'Lädt das Update herunter, prüft seine Signatur, ersetzt Nagori und startet es neu.',
      installHelpMacos:
        'macOS behandelt jedes Update als neue App. Um automatisches Einfügen weiter zu nutzen, müssen Sie es eventuell erneut in den Systemeinstellungen erlauben.',
      downloading: 'Update wird heruntergeladen …',
      downloadingProgress: 'Update wird heruntergeladen … {percent} %',
      installingUpdate: 'Update wird installiert – Nagori startet gleich neu.',
      installChanged: 'Das verfügbare Update hat sich geändert. Suche erneut nach Updates.',
      installInProgress: 'Ein Update wird bereits installiert.',
    },
    capabilities: {
      legend: 'Plattformfähigkeiten',
      help: 'Was Nagori auf deinem aktuellen Betriebssystem nutzen kann. Funktionen mit dem Status „Berechtigung erforderlich" werden verfügbar, sobald du in den Systemeinstellungen deines Betriebssystems den Zugriff erlaubst.',
      platform: 'Plattform',
      tier: 'Stufe',
      statuses: {
        available: 'Verfügbar',
        unsupported: 'Nicht unterstützt',
        requiresPermission: 'Berechtigung erforderlich',
        requiresExternalTool: 'Externes Werkzeug',
        experimental: 'Experimentell',
      },
      rows: {
        captureText: 'Text erfassen',
        captureImage: 'Bild erfassen',
        captureFiles: 'Dateien erfassen',
        writeText: 'Text schreiben',
        writeImage: 'Bild schreiben',
        clipboardMultiRepresentationWrite: 'Mehrfachdarstellung beim Zurückschreiben',
        autoPaste: 'Automatisches Einfügen',
        globalHotkey: 'Globales Tastenkürzel',
        frontmostApp: 'Vordergrund-App',
        permissionsUi: 'Berechtigungs-UI',
        updateCheck: 'Updateprüfung',
        previewQuickLook: 'Vorschau (Quick Look)',
      },
    },
  },
  keybindings: {
    selectNext: 'Nächstes Ergebnis',
    selectPrev: 'Vorheriges Ergebnis',
    selectFirst: 'Zum ersten springen',
    selectLast: 'Zum letzten springen',
    confirm: 'Auswahl einfügen',
    openActions: 'Schnellaktionen öffnen',
    togglePin: 'Anheften / lösen',
    delete: 'Löschen',
    openSettings: 'Einstellungen öffnen',
    close: 'Schließen',
    clearHistory: 'Verlauf löschen',
    selectAll: 'Alle auswählen',
    extendNext: 'Auswahl nach unten erweitern',
    extendPrev: 'Auswahl nach oben erweitern',
    quickLook: 'Übersicht',
  },
  time: {
    justNow: 'gerade eben',
    minutesAgo: (n: number): string => (n === 1 ? 'vor 1 Min.' : `vor ${n} Min.`),
    hoursAgo: (n: number): string => (n === 1 ? 'vor 1 Std.' : `vor ${n} Std.`),
    daysAgo: (n: number): string => (n === 1 ? 'vor 1 Tag' : `vor ${n} Tagen`),
  },
  errors: {
    unknown: 'Unbekannter Fehler.',
    storage: 'Speicherfehler.',
    search: 'Suchfehler.',
    platform: 'Plattformfehler.',
    permission: 'Fehlende Berechtigung.',
    ai: 'Fehler bei Schnellaktion.',
    policy: 'Aktion durch Richtlinie blockiert.',
    notFound: 'Nicht gefunden.',
    invalidInput: 'Ungültige Eingabe.',
    unsupported: 'Auf dieser Plattform nicht unterstützt.',
    configuration: 'Konfigurationsfehler. Dies ist ein Build-Defekt — bitte melden.',
    internal: 'Etwas ist schiefgelaufen. Bitte erneut versuchen.',
    forbidden: 'Für diesen Eintrag nicht verfügbar.',
    paste: 'Automatisches Einfügen fehlgeschlagen. Kopiert — bitte manuell einfügen.',
  },
  locales: {
    system: 'System (Betriebssystem folgen)',
    en: 'English',
    ja: '日本語',
    ko: '한국어',
    'zh-Hans': '简体中文',
    'zh-Hant': '繁體中文',
    de: 'Deutsch',
    fr: 'Français',
    es: 'Español',
  },
  permissionsWindow: {
    titleWelcome: 'Willkommen bei Nagori',
    titleManage: 'Automatisch einfügen',
    later: 'Später',
    done: 'Fertig',
    copyOnlyNote: 'Ohne Erlaubnis kopiert Nagori den Eintrag, und Sie fügen ihn mit ⌘V ein.',
    bannerTitle: 'Das Symbol oben in die Liste in den Systemeinstellungen ziehen',
    bannerNote: 'Ist Nagori schon dort, den Schalter einschalten.',
    manualToggle: 'Ohne Ziehen einrichten',
    manualSteps:
      'In den Systemeinstellungen unter der Liste auf + klicken, Nagori unter Programme wählen und auf Öffnen klicken.',
    manualPath: (pane) => `Systemeinstellungen → Datenschutz & Sicherheit → ${pane}`,
    panes: {
      accessibilityList: 'Bedienungshilfen',
      protectionOverride: 'Umgehen von Schutzfunktionen für System und Apps',
    },
    autoPasteTitle: 'Automatisch einfügen',
    autoPasteDescription:
      'Fügt den gewählten Eintrag direkt in die App ein, die Sie gerade verwenden.',
    checklistLabel: 'Einrichtungsschritte',
    stepDone: 'Erledigt',
    steps: {
      open: (pane) => `„${pane}“ in den Systemeinstellungen öffnen`,
      addApp: 'Unter der Liste auf + klicken, „App auswählen …“ wählen und Nagori hinzufügen',
      addAppDetail: 'Nagori im Ordner „Programme“ auswählen und auf „Öffnen“ klicken.',
      chooseApps: 'Apps zum Einfügen auswählen',
      chooseAppsDetail:
        'Apps hinzufügen und jeweils auf „Immer“ stellen. „Den gesamten Mac und alle Apps steuern“ nur einschalten, wenn es überall gelten soll. Apps mit „Erst fragen“ erhalten nur eine Kopie.',
      checkPerApp: 'Jede App prüfen, in die eingefügt wird',
      checkPerAppDetail:
        'Nagori kann „Immer“ und „Erst fragen“ nicht unterscheiden. Stehen die Apps zum Einfügen auf „Immer“, ist nichts weiter nötig. „Den gesamten Mac und alle Apps steuern“ muss dafür nicht eingeschaltet sein.',
      dragIntoList: 'Das Symbol oben in die Liste ziehen',
      dragIntoListDetail:
        'Falls das Ziehen schwierig ist, unter der Liste auf + klicken und Nagori wählen.',
      switchOn: 'Den Schalter für Nagori einschalten',
    },
    allow: 'Erlauben …',
    checking: 'Wird geprüft …',
    granted: 'Erlaubt',
    limited: 'Pro App erlaubt',
    limitedNote:
      'Automatisches Einfügen funktioniert in Apps mit „Immer“. Apps mit „Erst fragen“ erhalten nur eine Kopie.',
    changeApps: 'Apps ändern …',
    unknown: 'Prüfung fehlgeschlagen',
    recheck: 'Erneut prüfen',
    retry: 'Erneut versuchen',
    paneFailed: 'Die Systemeinstellungen ließen sich nicht öffnen. Öffne:',
    paneClosed: 'Die Systemeinstellungen wurden geschlossen.',
    reopen: 'Systemeinstellungen öffnen',
    timedOut: 'Die Berechtigung ist noch nicht eingeschaltet.',
    shortcutTitle: 'Palette öffnen',
    shortcutSet: 'Tastenkürzel festlegen …',
    shortcutChange: 'Ändern …',
    windowLabel: 'Berechtigungen',
  },
  toasts: {
    autoPasteFailedTitle: 'Automatisches Einfügen fehlgeschlagen',
    autoPasteFailedFallback: 'Automatisches Einfügen fehlgeschlagen.',
    hotkeyRegisterFailedTitle: 'Tastenkürzel nicht verfügbar',
    hotkeyRegisterFailedFallback:
      'Registrierung des konfigurierten globalen Tastenkürzels fehlgeschlagen.',
    openSettings: 'Einstellungen',
    dismiss: 'Schließen',
    accessibilityGrantedTitle: 'Automatisches Einfügen ist bereit',
  },
};

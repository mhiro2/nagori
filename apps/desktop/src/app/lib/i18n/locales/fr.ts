import { joinCounts } from '../joinCounts';
import type { Messages } from './en';

export const fr: Messages = {
  palette: {
    placeholder: 'Rechercher dans l’historique…',
    searchLabel: 'Rechercher dans l’historique du presse-papiers',
    resultsLabel: 'Historique du presse-papiers',
    searching: 'Recherche…',
    resultCount: (count: number): string =>
      count <= 1 ? `${count} résultat` : `${count.toLocaleString('fr')} résultats`,
    empty: 'Aucun historique pour le moment.',
    emptyStates: {
      start: 'Copiez du texte pour commencer votre historique.',
      noMatches: 'Aucune entrée ne correspond à cette recherche.',
      noQuickMatches:
        'La recherche rapide n’a rien trouvé. Cherchez dans tout l’historique pour inclure aussi les éléments plus anciens.',
      searchFullHistory: 'Chercher dans tout l’historique',
      noFullHistoryMatches: 'Aucun élément ne contient ce texte.',
      notInResults: 'Pas dans la liste ?',
      noFilterMatches: 'Aucune entrée ne correspond à ces filtres.',
      capturePaused:
        'La capture est en pause. Reprenez-la ci-dessous pour enregistrer de nouvelles entrées.',
      retry: 'Réessayer',
      clearSearch: 'Effacer la recherche et les filtres',
    },
    fallback: '(Runtime Tauri non démarré) Les éléments récemment copiés apparaîtront ici.',
    screenshotBadge: 'Capture',
    selectionLeftList:
      'L’élément sélectionné a quitté la liste, rien n’a donc été fait. Choisissez de nouveau un élément.',
    selectionChanged:
      'La sélection a changé avant l’exécution, rien n’a donc été fait. Sélectionnez de nouveau.',
    multiSelect: {
      start: 'Sélection multiple',
      add: 'Sélectionner',
      remove: 'Retirer de la sélection',
      order: (n) => `Numéro ${n.toLocaleString('fr')} dans le texte réuni`,
      notJoined: 'Absent du texte réuni',
      rangeStart: 'Début de la plage',
    },
    combine: {
      title: (n) => `Assemblage de ${n.toLocaleString('fr')}`,
      result: 'Résultat',
      orderList: 'Ordre de la liste',
      orderReversed: 'Inversé',
      separator: 'Séparateur',
      separators: {
        newline: 'Saut de ligne',
        blank_line: 'Ligne vide',
        space: 'Espace',
      },
      leftOut: ({ images, files, masked, other }) =>
        `Non inclus : ${joinCounts('fr', ', ', [
          [images, '{n} image', '{n} images'],
          [files, '{n} élément fichier', '{n} éléments fichier'],
          [masked, '{n} élément masqué', '{n} éléments masqués'],
          [other, '{n} autre élément', '{n} autres éléments'],
        ])}`,
      blocked: {
        nothing:
          'Rien de la sélection ne peut être assemblé : images, fichiers et éléments masqués sont exclus.',
        tooLarge:
          'Assemblés, ces éléments dépassent la taille maximale d’un élément. Sélectionnez-en moins.',
      },
      changed:
        'Un élément sélectionné a été modifié, masqué ou supprimé : rien n’a été copié ni collé. Vérifiez la sélection et réessayez.',
      truncated: (n) =>
        `Affichage des ${n.toLocaleString('fr')} premiers caractères ; copier et coller assemblent le texte complet.`,
      loading: 'Chargement du texte assemblé…',
    },
    pinnedSection: {
      title: 'Épinglés',
      history: 'Historique',
      held: 'Des éléments épinglés sélectionnés gardent cette section ouverte. Effacez la sélection pour la replier.',
      capped: (count) =>
        `Affichage des ${count.toLocaleString('fr')} premiers éléments épinglés. Recherchez pour trouver les autres.`,
      showAll: (count) => `Tout afficher (${count.toLocaleString('fr')} de plus)`,
    },
    resultLimit: {
      showing: (count: number): string =>
        `Affichage des ${count.toLocaleString('fr')} premières entrées.`,
      showMore: 'Afficher plus',
      loadFailed: "Impossible de charger d'autres entrées.",
      reached: (count: number): string =>
        `Affichage des ${count.toLocaleString('fr')} premières entrées. Affinez la recherche ou utilisez des filtres pour atteindre les entrées plus anciennes.`,
      allShown: (count: number): string => `Affichage des ${count.toLocaleString('fr')} entrées.`,
    },
    hints: {
      paste: 'Coller',
      pasteCombined: (n) =>
        n === 1 ? 'Coller 1 élément' : `Coller ${n.toLocaleString('fr')} éléments`,
      copyCombinedAndReturn: (n) =>
        n === 1
          ? 'Copier 1 élément et revenir'
          : `Copier ${n.toLocaleString('fr')} éléments et revenir`,
      copyCombined: (n) =>
        n === 1 ? 'Copier 1 élément' : `Copier ${n.toLocaleString('fr')} éléments`,
      actions: 'Actions',
      settings: 'Paramètres',
      preview: 'Aperçu',
      keepOpen: 'Garder la palette ouverte',
      keepOpenOn: 'Reste ouverte — Échap la ferme',
    },
    filters: {
      menuLabel: 'Filtres',
      menuActive: (n) => `Filtres (${n} actifs)`,
      today: 'Aujourd’hui',
      yesterday: 'Hier',
      last7days: '7 derniers jours',
      last30days: '30 derniers jours',
      pinned: 'Épinglés',
      kindText: 'Texte',
      kindUrl: 'URL',
      kindCode: 'Code',
      kindImage: 'Image',
      kindFiles: 'Fichiers',
      dateGroup: 'Date',
      typeGroup: 'Type',
      sourceGroup: 'Application source',
      allApps: 'Toutes les apps',
      backToFilters: 'Retour aux filtres',
      searchApps: 'Rechercher des apps',
      noAppMatches: 'Aucune app correspondante',
      appliedLabel: 'Filtres actifs',
      remove: (label) => `Retirer le filtre : ${label}`,
      clearAll: 'Tout retirer',
      retained: 'Conservés de la dernière fois',
    },
    clearHistory: {
      title: 'Effacer l’historique ?',
      description: 'Tous les éléments non épinglés seront supprimés.',
      pinnedKept: 'Les éléments épinglés sont conservés.',
      undoWarning: 'Cette action est irréversible.',
      cancel: 'Annuler',
      confirm: 'Effacer l’historique',
      failed: 'Impossible d’effacer l’historique.',
    },
    fileList: {
      more: (overflow) => `+${overflow.toLocaleString('fr')}`,
      locations: (count) =>
        count === 1 ? '1 emplacement' : `${count.toLocaleString('fr')} emplacements`,
      rowAria: ({ total, names, location }) => {
        const head = total === 1 ? names : `${total.toLocaleString('fr')} fichiers : ${names}`;
        return location ? `${head}, dans ${location}` : head;
      },
    },
  },
  privacyOutcome: {
    secret: {
      label: 'Masqué',
      description:
        'Contient un secret : l’aperçu le masque et la suppression l’efface immédiatement.',
    },
    private: {
      label: 'Privé',
      description: 'Traité comme privé : l’aperçu est masqué et les images n’ont pas de miniature.',
    },
    blocked: {
      label: 'Bloqué',
      description:
        'Bloqué par une règle de confidentialité : le contenu est caché et ne peut pas être collé.',
    },
  },
  rankReason: {
    name: 'Nom',
    exact: 'Exact',
    prefix: 'Préfixe',
    substring: 'Correspondance',
    fullText: 'Texte',
    fuzzy: 'Approx.',
    semantic: 'Sémantique',
    recent: 'Récent',
    frequent: 'Fréquent',
    pinned: 'Épinglé',
  },
  preview: {
    copy: 'Copier',
    copied: 'Copié',
    empty: 'Sélectionnez un élément à prévisualiser.',
    loading: 'Chargement de l’aperçu…',
    retry: 'Réessayer',
    matches: {
      label: 'Correspondances',
      count: (count: number): string =>
        count <= 1 ? `${count} correspondance` : `${count.toLocaleString('fr')} correspondances`,
      position: (current: number, total: number): string =>
        `${current.toLocaleString('fr')} / ${total.toLocaleString('fr')}`,
      previous: 'Correspondance précédente',
      next: 'Correspondance suivante',
    },
    selectedCharacters: (n) =>
      n === 1 ? '1 caractère sélectionné' : `${n.toLocaleString('fr')} caractères sélectionnés`,
    details: 'Détails',
    truncated: 'Aperçu tronqué.',
    truncation: {
      headOnly: ({ shown, total }: { shown: string; total: string }): string =>
        `Affichage des ${shown} premiers sur ${total}.`,
      headAndTail: ({ elided }: { elided: string }): string =>
        `Début et fin affichés ; ${elided} omis au milieu.`,
      elidedMatch: 'Une correspondance de recherche se trouve dans la partie omise.',
      expand: 'Afficher tout le contenu',
      expanding: 'Chargement du contenu complet…',
    },
    fields: {
      id: 'id',
      sensitivity: 'sensibilité',
      source: 'source',
      size: 'taille',
      rank: 'rang',
      match: 'correspondance',
    },
    additionalData: 'Autres données du presse-papiers',
    clipboardCategory: { image: 'Image', text: 'Texte', files: 'Fichiers' },
    none: '—',
    summary: {
      lines: (count: number): string =>
        count <= 1 ? `${count} ligne` : `${count.toLocaleString('fr')} lignes`,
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
      loading: 'Chargement de l’image…',
      unavailable: 'Image indisponible.',
      alt: 'Aperçu de l’image du presse-papiers',
      recognizedText: "Texte dans l'image",
    },
    fileList: {
      summary: (shown: number, total: number): string =>
        total === shown
          ? total <= 1
            ? `${total} fichier`
            : `${total.toLocaleString('fr')} fichiers`
          : `${shown.toLocaleString('fr')} / ${total.toLocaleString('fr')} fichiers`,
      moreFiles: (count: number): string =>
        count <= 1
          ? `+${count} fichier de plus`
          : `+${count.toLocaleString('fr')} fichiers de plus`,
      inFolder: (prefix: string): string => `dans ${prefix}`,
      location: 'Emplacement',
      fileRowAria: ({ name, location }: { name: string; location: string | null }): string =>
        location ? `${name}, dans ${location}` : name,
      thumbnailAlt: 'Image jointe',
    },
    url: {
      punycodeBadge: 'punycode',
      punycodeBadgeTitle: ({ ascii }: { ascii: string }): string =>
        `Hôte IDN. Forme ASCII : ${ascii}`,
      openHint: 'Entrée pour ouvrir',
      confirmTitle: 'Ouvrir ce lien ?',
      confirmDescription: 'Le lien s’ouvrira dans votre navigateur par défaut.',
      confirmHostLabel: 'Site',
      confirm: 'Ouvrir',
      cancel: 'Annuler',
      openFailed: 'Impossible d’ouvrir l’URL.',
    },
  },
  status: {
    captureOn: 'Capture active',
    capturePaused: 'Capture en pause',
    entryCount: (n: number): string =>
      n <= 1 ? `${n} élément affiché` : `${n.toLocaleString('fr')} éléments affichés`,
    entryCountShort: (n) => n.toLocaleString('fr'),
    selectedCount: (n: number): string =>
      n <= 1 ? `${n} sélectionné` : `${n.toLocaleString('fr')} sélectionnés`,
    fullHistorySearch: 'Recherche dans tout l’historique',
    combinedCopyHint: 'Les lignes copiées sont réunies et enregistrées comme nouvel élément',
    clearSelection: 'Effacer la sélection',
    selectionLimit: (n) => `Jusqu’à ${n.toLocaleString('fr')} éléments sélectionnables à la fois`,
    selectionCleared: 'Sélection effacée',
    autoPasteOff: 'Collage automatique désactivé — non autorisé',
    autoPasteOffShort: '⚠ Collage automatique désactivé',
    autoPasteOffAria:
      'Collage automatique désactivé : autorisez-le dans Réglages Système. Configurer le collage automatique.',
    pasteDiagnostics: {
      label: '⚠ Échec du collage automatique',
      toolFallback: "l'outil de collage",
      notice: {
        copiedNotPasted: 'Copié, mais pas collé',
        nothingPasted: 'Rien n’a été collé',
      },
      hint: {
        accessibilityMissing:
          'Le collage automatique doit être autorisé dans Réglages Système. Copié — collez manuellement.',
        toolMissing: ({ tool }) =>
          `Échec du collage automatique : ${tool} n'est pas installé. Copié — installez ${tool} ou collez manuellement.`,
        timeout:
          'Le collage automatique a expiré — le compositeur est peut-être occupé. Copié — collez manuellement ou réessayez.',
        synthUnsupported:
          "Le collage automatique n'est pas disponible sur cette plateforme. Copié — collez manuellement.",
        previousAppLost:
          "Collage automatique ignoré : impossible de revenir à l'app source. Copié — collez manuellement.",
        clipboardChanged:
          'Collage automatique annulé : le presse-papiers a changé après la copie, rien n’a été collé. Copiez à nouveau.',
        targetNotAllowed:
          'Non collé : le collage automatique n’est pas autorisé dans cette app. Copié — appuyez sur ⌘V ou ajoutez l’app dans Réglages Système.',
        unknown: 'Échec du collage automatique. Copié — collez manuellement.',
      },
    },
    captureSkipped: {
      label: '⚠ Copie non enregistrée',
      otp: "La dernière copie ressemblait à un code à usage unique et n'a pas été enregistrée.",
      secret: "La dernière copie a été classée comme confidentielle et n'a pas été enregistrée.",
      passwordManagerExtension:
        "La dernière copie provenait d’une extension de navigateur de gestionnaire de mots de passe et n'a pas été enregistrée.",
    },
  },
  actionMenu: {
    title: 'Actions rapides',
    close: 'Fermer',
    back: 'Retour aux actions',
    original: 'Original',
    originalPartial: 'Affiché en partie',
    actions: {
      SummarizeFirstSentence: 'Résumer (première phrase)',
      FormatJson: 'Formater JSON',
      ExtractTasks: 'Extraire les tâches',
      RedactSecrets: 'Masquer les secrets',
    },
    aiActions: {
      Summarize: 'Résumer',
      Translate: 'Traduire',
      Rewrite: 'Reformuler',
      FormatMarkdown: 'Formater en Markdown',
      ExtractTasks: 'Organiser les tâches',
      ExplainCode: 'Expliquer le code',
    },
    translateTo: 'Traduire en',
    translationLanguageMissing:
      'Il manque à macOS une langue nécessaire à cette traduction. Téléchargez-la dans Réglages Système → Général → Langue et région → Langues de traduction.',
    aiBadge: 'IA',
    aiCancel: 'Annuler',
    aiUnavailable: 'Les actions IA sont indisponibles pour le moment.',
    aiChecking: 'Vérification de la disponibilité des actions IA…',
    aiDisabled: 'Les actions IA sont désactivées dans les réglages.',
    aiPreparing: 'Le modèle sur l’appareil est encore en préparation. Réessayez bientôt.',
    aiLanguageUnsupported: 'Les actions IA ne prennent pas encore en charge cette langue.',
    notApplicable: {
      image: 'Les actions ne s’appliquent pas aux images.',
      fileList: 'Les actions ne s’appliquent pas aux fichiers.',
      url: 'Cette action ne s’applique pas aux URL.',
    },
    aiRemediation: {
      'ai.unavailable.apple_intelligence_not_enabled':
        'Activez Apple Intelligence dans Réglages Système pour utiliser les actions IA.',
      'ai.unavailable.device_not_eligible':
        'Ce Mac n’est pas compatible avec Apple Intelligence (puce Apple requise).',
      'ai.unavailable.model_not_ready':
        'Le modèle sur l’appareil est encore en cours de téléchargement. Réessayez bientôt.',
      'ai.unavailable.asset_missing': 'Une ressource requise sur l’appareil est indisponible.',
      'ai.unavailable.rate_limited': 'Le modèle sur l’appareil est occupé. Réessayez bientôt.',
    },
    tauriRequired: 'Les actions rapides nécessitent le runtime Tauri.',
    generating: 'Génération…',
    working: 'En cours…',
    done: 'Terminé',
    resultTitle: 'Résultat',
    copyResult: 'Copier',
    copyFailed: 'Impossible de copier le résultat.',
    saveFailed: 'Impossible d’enregistrer le résultat.',
    copied: 'Copié',
    saveResult: 'Enregistrer comme nouvelle entrée',
    saved: 'Enregistré',
    previousResult: 'Résultat précédent',
    pasteResult: 'Coller',
    pasteFailed: 'Impossible de coller le résultat.',
    nameEntry: 'Nommer…',
    editText: 'Modifier le texte',
    extractText: 'Extraire le texte',
    notReadable: 'Les images masquées ne sont pas lues.',
    noTextFound: "Aucun texte n'a été trouvé dans cette image.",
    imageOnly: 'Seules les images contiennent du texte à extraire.',
    notEditable: 'Les éléments masqués ne peuvent pas être modifiés.',
    editResult: 'Modifier',
    editorLabel: 'Texte du résultat modifiable',
    updateEntry: "Mettre à jour l'élément",
    updated: 'Mis à jour',
    updateFailed: "Impossible de mettre à jour l'élément :",
    updateChanged:
      'Il a été modifié entre-temps. Enregistrez votre texte comme nouvelle entrée, ou rouvrez l’éditeur pour partir du texte actuel.',
    fillTemplate: 'Remplir les champs…',
    fillForm: {
      title: 'Remplir les champs',
      hint: 'Chaque {{champ}} est demandé une fois et rempli partout où il apparaît. L’élément épinglé reste inchangé et le texte rempli n’est pas enregistré.',
      fill: 'Remplir',
      cancel: 'Annuler',
      noFields: 'Cet élément épinglé ne contient aucun champ {{champ}} à remplir.',
      tooLarge: 'Le texte rempli dépasse la taille maximale d’un élément.',
      tooManyFields: (n) => `Cet élément épinglé a plus de ${n} champs différents à remplir.`,
    },
    nameForm: {
      title: 'Nommer cet élément',
      name: 'Nom',
      aliases: 'Trouvé aussi avec',
      aliasesHint: 'Séparez les mots par des virgules.',
      save: 'Enregistrer le nom',
      remove: 'Supprimer le nom',
      cancel: 'Annuler',
      pinNote: 'Nommer un élément l’épingle aussi.',
    },
  },
  pastePicker: {
    pasteTitle: 'Coller en tant que',
    copyTitle: 'Copier en tant que',
    noAlternative: 'Aucun autre format',
    optionsFailed: 'Formats indisponibles',
    keepOriginal: 'Conserver le format d’origine',
    categories: {
      files: 'Fichiers',
      image: 'Image',
      plainText: 'Texte brut',
      html: 'Texte mis en forme',
      richText: 'Texte mis en forme',
    },
    descriptions: {
      original: 'Conserve tous les formats de la copie',
      files: 'Les fichiers eux-mêmes, comme depuis le gestionnaire de fichiers',
      image: 'L’image, pour les éditeurs d’images et les discussions',
      plainText: 'Le texte seul, sans polices, liens ni mise en page',
      html: 'Conserve liens, gras et listes',
      richText: 'Conserve polices et styles, pour les traitements de texte',
    },
    keys: {
      select: 'Sélectionner',
      paste: 'Coller',
      copy: 'Copier',
      cancel: 'Annuler',
    },
  },
  contextMenu: {
    label: 'Actions de l’élément',
    paste: 'Coller',
    copy: 'Copier',
    pasteAs: 'Coller comme…',
    copyAndReturn: 'Copier et revenir',
    copyAs: 'Copier en tant que…',
    pin: 'Épingler',
    unpin: 'Désépingler',
    addToSelection: 'Sélectionner',
    removeFromSelection: 'Retirer de la sélection',
    clearSelection: 'Effacer la sélection',
    deleteCount: (n) => `Supprimer (${n.toLocaleString('fr')})`,
    actions: 'Actions…',
    delete: 'Supprimer',
  },
  settings: {
    title: 'Paramètres',
    backToPalette: 'Retour à la palette',
    loading: 'Chargement…',
    statusSaving: 'Enregistrement…',
    statusError: 'Modifications non enregistrées ({error})',
    tauriRequired: 'L’enregistrement des paramètres nécessite le runtime Tauri.',
    moreInfo: 'En savoir plus',
    unitMib: 'MiB',
    tabs: {
      general: 'Général',
      appearance: 'Apparence',
      shortcuts: 'Raccourcis',
      privacy: 'Confidentialité',
      ai: 'IA',
      cli: 'CLI',
      advanced: 'Avancé',
    },
    nav: {
      label: 'Pages des réglages',
      pageSelect: 'Page',
    },
    general: {
      recordingSection: 'Historique et collage',
      startupSection: 'Démarrage et affichage',
      autoPastePermissionNeeded:
        'Autorisez-le dans Réglages Système pour l’utiliser. La copie fonctionne sans.',
      autoPastePermissionGrant: 'Autoriser…',
      autoPastePermissionUnknown: 'Impossible de vérifier l’autorisation.',
      autoPasteLimited:
        'Le collage automatique fonctionne dans les apps réglées sur « Toujours ». Celles réglées sur « Demander d’abord » reçoivent seulement une copie.',
      autoPasteChangeApps: 'Modifier les apps…',
      autoPastePermissionRecheck: 'Vérifier à nouveau',
      autoPasteToolNeeded:
        'Le collage automatique sous Wayland utilise l’outil wtype. Installez-le avec votre gestionnaire de paquets.',
    },
    shortcuts: {
      openPaletteSection: 'Ouvrir la palette',
    },
    advanced: {
      pasteSection: 'Collage',
    },
    ai: {
      enabled: 'Actions IA',
      enabledHelp: 'Résume, traduit et reformule le texte que vous copiez.',
      usage: {
        label: 'Mode d’emploi',
        open: (keys) =>
          `Choisissez un texte de l’historique, puis ouvrez les actions avec ${keys} ou un clic droit.`,
        openByMenu: (menu) =>
          `Faites un clic droit sur un texte de l’historique, puis choisissez « ${menu} ».`,
        actions: {
          Summarize: 'raccourcit un long texte',
          Translate: 'le passe dans une autre langue',
          Rewrite: 'améliore la formulation',
        },
      },
      dataHandling: {
        label: 'Traitement des données',
        items: [
          'L’IA s’exécute sur ce Mac.',
          'Le texte copié n’est envoyé nulle part.',
          'Les modèles et données de langue nécessaires sont téléchargés depuis Apple.',
          'La traduction peut envoyer à Apple des données d’utilisation, sans le texte.',
        ],
      },
      otherSection: 'Autres',
      advanced: 'Réglages avancés',
      allowStreaming: 'Diffuser les résultats au fil de la génération',
      allowStreamingHelp:
        'Affiche la sortie partielle pendant que le modèle écrit. Désactivez pour n’afficher que le résultat final.',
      semanticIndex: 'Index pour la recherche par le sens',
      semanticIndexHelp: 'Aucune recherche ne l’utilise pour l’instant. Crée seulement l’index.',
      semanticIndexStorage:
        'Enregistre dans la base locale des valeurs numériques calculées sur cet appareil à partir de vos éléments. La désactivation arrête la création ; ce qui existe déjà reste.',
      semanticIndexAcPowerOnly: 'Créer uniquement sur secteur',
      semanticIndexAcPowerOnlyHelp: 'Attend sur batterie pour économiser l’énergie.',
      imageTextIndex: 'Rechercher le texte des images',
      imageTextIndexHelp:
        'Retrouve les captures d’écran de l’historique grâce au texte qu’elles montrent.',
      imageTextIndexDetails: (extract) => [
        'Indépendant des actions IA. Le texte est reconnu sur ce Mac.',
        'Le texte qui semble sensible est enregistré masqué, et son image est cachée.',
        'La désactivation efface le texte reconnu ; les images restent.',
        `« ${extract} », dans les actions d’une image, fonctionne dans les deux cas.`,
      ],
      semanticIndexRebuild: 'Reconstruire l’index',
      semanticIndexStatus: 'État de l’index',
      semanticIndexProgress: ({ percent, indexed, total, pending }) =>
        `${percent} % (${indexed.toLocaleString('fr')} / ${total.toLocaleString('fr')}, ${pending.toLocaleString('fr')} en attente)`,
      semanticIndexStateReady: 'À jour',
      semanticIndexStateIndexing: 'Indexation…',
      semanticIndexStatePaused: 'En attente du secteur',
      semanticIndexStateUnavailable:
        'Création impossible pour le moment. Le modèle sur l’appareil est peut-être absent ou en cours de téléchargement.',
      semanticIndexStateUnsupported: 'Non pris en charge sur cet appareil',
      textActions: 'Résumer et reformuler',
      textActionsHelp: 'Activez Apple Intelligence dans Réglages Système.',
      statusAvailable: 'Disponible',
      statusSupported: 'Pris en charge',
      statusUnavailable: 'Indisponible',
      statusUnsupported: 'Non pris en charge sur ce Mac',
      statusNeedsSetup: 'À configurer',
      statusDisabled: 'Désactivé',
      statusChecking: 'Vérification…',
      statusUnknown: 'Vérification impossible',
    },
    capture: {
      captureKinds: 'Types de capture',
      captureKindsHelp: 'Les types désactivés ne sont pas enregistrés.',
      captureKindOptions: {
        text: 'Texte',
        url: 'URL',
        code: 'Code',
        image: 'Image',
        fileList: 'Fichiers',
        richText: 'Texte enrichi',
        unknown: 'Inconnu',
      },
      enabled: 'Enregistrer l’historique',
      autoPaste: 'Collage automatique',
      autoPasteHelp: 'Colle l’élément choisi dans l’app que vous utilisiez.',
      pasteFormatDefault: 'Format de collage par défaut',
      pasteFormatOptions: {
        preserve: 'Conserver',
        plain_text: 'Texte brut',
      },
      hotkey: 'Raccourci global',
    },
    retention: {
      maxCount: 'Nombre maximal',
      section: 'Limites de l’historique',
      sectionHelp:
        'Ce qui dépasse une limite est supprimé du plus ancien au plus récent, y compris l’existant. Les éléments épinglés sont toujours conservés.',
      maxDays: 'Conservation (jours)',
      maxDaysPlaceholder: '0 = illimité',
      maxDaysHelp: '0 = sans expiration',
      maxTotalBytes: 'Limite de stockage totale',
      maxTotalBytesPlaceholder: '0 = illimité',
      maxTotalBytesHelp: '0 = sans limite. Les éléments épinglés ne comptent pas.',
      pasteDelayMs: 'Délai de collage (ms)',
    },
    privacy: {
      appDenylistPatterns: 'Apps à exclure',
      appDenylistPatternsExample: 'Exemple : Slack ou com.example.app',
      regexDenylist: 'Motifs à exclure',
      regexDenylistExample: 'Exemple : INTERNAL-\\d+',
      exclusionNone: 'Aucun',
      exclusionCount: (count) =>
        count === 1 ? '1 entrée' : `${count.toLocaleString('fr')} entrées`,
      exclusionErrors: (count) =>
        count === 1 ? '1 erreur' : `${count.toLocaleString('fr')} erreurs`,
      exclusionEdit: 'Modifier',
      exclusionDone: 'Terminé',
      secretHandling: 'En cas de détection',
      secretHandlingOptions: {
        block: 'Ne pas enregistrer',
        store_redacted: 'Enregistrer masqué (par défaut)',
        store_full: 'Enregistrer tel quel',
      },
      secretHandlingDescriptions: {
        block: 'L’élément entier n’entre pas dans l’historique.',
        store_redacted:
          'Enregistre l’élément en masquant la partie détectée. S’il ne reste rien d’autre, il n’est pas enregistré.',
        store_full: 'Enregistre l’original et le masque dans la liste et l’aperçu.',
      },
      secretDetection: {
        label: 'Ce qui peut être détecté',
        items: [
          'Clés d’API et jetons d’accès (AWS, GitHub)',
          'Réglages contenant un mot de passe, un jeton ou une clé (password=…, api_key: …)',
          'Jetons de connexion (JWT)',
          'Clés privées (PEM, PuTTY)',
          'Numéros de carte bancaire',
        ],
        note: 'Toutes les informations sensibles ne peuvent pas être détectées. Un mot de passe seul, les noms, adresses, numéros de téléphone et adresses e-mail ne le sont pas.',
        images:
          'Si l’une d’elles se trouve dans le texte d’une image, l’image est conservée mais masquée, quel que soit votre choix.',
      },
      secretExamples: {
        label: 'Comparer sur un exemple',
        copied: 'Copié (fictif) :',
        option: 'Choix',
        stored: 'Reste dans l’historique',
        nothing: 'Rien',
        maskedOnScreen: 'masqué à l’écran',
        note: 'L’historique n’est pas chiffré, quel que soit votre choix.',
      },
      appDenylistPasswordManagers: 'Bloquer les gestionnaires de mots de passe',
      appDenylistPasswordManagersHelp:
        'Rejette les captures provenant des gestionnaires de mots de passe fournis (1Password, Bitwarden, KeePassXC, Apple Passwords) via des identifiants exacts. Le préréglage est figé et non modifiable. Recommandé ; gardez l’option activée sauf si vous devez réellement coller depuis un gestionnaire de mots de passe via le presse-papiers. Sur macOS, les copies issues des extensions Chrome de 1Password, Bitwarden et LastPass sont aussi rejetées lorsque le navigateur les identifie comme source.',
      appDenylistPresetLoading: 'Chargement de la liste des gestionnaires de mots de passe…',
      appDenylistPresetFailed:
        'Impossible de charger la liste des gestionnaires de mots de passe : cette protection ne peut pas encore être activée.',
      appDenylistPresetRetry: 'Réessayer',
      appDenylistPatternsHelp:
        'Une sous-chaîne par ligne — toute capture dont le nom d’app source, l’ID de bundle ou le chemin d’exécutable contient l’une d’elles est ignorée (insensible à la casse). Utilisez cette liste pour les apps hors préréglage, par exemple Dashlane, LastPass ou des outils internes.',
      appDenylistUnsupported:
        'Votre session de bureau n’expose pas l’app au premier plan, donc le blocage par app ne correspondrait silencieusement à rien. Utilisez plutôt « Motifs à exclure » ci-dessous ou « Types de capture » dans Général pour restreindre ce qui est capturé.',
      regexDenylistHelp:
        'Un motif par ligne (ex. INTERNAL-\\d+). Toute correspondance est ignorée avant d’atteindre l’historique. Chaque motif doit faire moins de 256 octets (UTF-8) et ne pas dépasser 3 niveaux de parenthèses ( ) non échappées ; scindez les règles complexes sur plusieurs lignes plutôt que d’imbriquer des groupes.',
      otpDetection: 'Détecter les codes à usage unique',
      otpDetectionHelp:
        'Traite un élément composé seulement de 6 à 8 chiffres comme un code à usage unique et ne l’enregistre jamais, quel que soit votre choix ci-dessous pour les informations sensibles.',
      storeFullWarning:
        'Les secrets sont enregistrés sans chiffrement, tels que copiés. Toute personne pouvant lire vos fichiers ou leurs sauvegardes peut les lire.',
      storeFullConfirm: {
        title: 'Enregistrer les secrets en clair ?',
        body: 'Les clés d’API, jetons et clés privées seront enregistrés tels que copiés, sans masquage ni chiffrement.',
        risk: 'La base n’est pas chiffrée. Toute personne pouvant lire le répertoire de données ou ses sauvegardes peut récupérer les valeurs d’origine.',
        cancel: 'Annuler',
        confirm: 'Enregistrer en clair',
      },
      permanentDeleteOnDelete: 'Effacer du disque les entrées supprimées immédiatement',
      permanentDeleteOnDeleteHelp:
        'Si activé, supprimer une entrée l’efface immédiatement du disque. Sinon, une entrée supprimée disparaît aussitôt de la liste mais n’est effacée du disque qu’un peu plus tard, lors du nettoyage périodique. Les entrées Secret sont toujours effacées immédiatement. Les copies présentes dans des sauvegardes ne sont pas concernées.',
      purgeDeletedRunning: 'Effacement…',
      purgeDeletedDone: '{count} entrées supprimées effacées du disque.',
      cloudSyncTitle: 'Le dossier de données se trouve dans un dossier synchronisé',
      cloudSyncBody: (provider) =>
        `Votre historique du presse-papiers est stocké dans ${provider} sans chiffrement ; le client de synchronisation peut donc téléverser tout votre historique vers le cloud. Déplacez le dossier de données hors du dossier synchronisé (ou excluez-le de la synchronisation) et activez le chiffrement du disque.`,
      cloudSyncPath: 'Emplacement',
      regexDenylistAutosaveHint:
        'Les modifications sont enregistrées automatiquement une fois les erreurs regex corrigées.',
      regexErrors: {
        lineLabel: 'Ligne {line} :',
        tooLong:
          'trop long ({bytes} octets > {limit}). Scindez le motif sur plusieurs lignes ou supprimez les branches inutiles.',
        tooNested:
          'imbrication de parenthèses {depth} au-delà de la limite {limit}. Aplatissez les groupes (utilisez une seule fois (?: … )) ou scindez sur plusieurs lignes.',
        invalidSyntax:
          'syntaxe regex invalide : {error}. Échappez les métacaractères littéraux avec \\\\ ou réécrivez le motif.',
        empty: 'entrée vide — supprimez la ligne vide ou saisissez un motif.',
      },
      exclusionSection: 'Ce qui n’est pas enregistré',
      sensitiveSection: 'Traitement des informations sensibles',
      sensitiveSectionHelp:
        'Repère les informations aux formats connus : clés d’API, mots de passe dans des réglages, clés privées, numéros de carte bancaire.',
      exclusionSectionHelp:
        'S’applique aux nouvelles copies. Les éléments déjà enregistrés restent jusqu’à leur suppression.',
      deletionSection: 'Effacement de l’historique',
      deletionSectionHelp:
        'Un élément supprimé disparaît aussitôt de la liste. Ceux qui contiennent des secrets sont aussi effacés du disque aussitôt ; les autres un peu plus tard, sauf si vous en décidez autrement ci-dessous.',
      purgeDeletedLabel: 'Effacer du disque les éléments supprimés',
      purgeDeletedButton: 'Effacer maintenant',
      appDenylistPatternsShort:
        'Un nom d’app, identifiant de bundle ou fragment de chemin par ligne.',
      regexDenylistShort:
        'Une expression régulière par ligne. Le contenu correspondant n’est pas enregistré.',
    },
    cli: {
      ipcEnabled: 'Autoriser les connexions depuis la CLI',
      install: {
        legend: 'Outil en ligne de commande',
        help: 'Installez l’outil en ligne de commande `nagori` fourni dans ~/.local/bin pour rechercher et coller l’historique depuis un terminal.',
        button: 'Installer la CLI nagori',
        reinstall: 'Réinstaller',
        installing: 'Installation…',
        statusInstalled: 'nagori est lié à {path}.',
        statusNotInstalled: 'L’outil en ligne de commande nagori n’est pas encore installé.',
        installed: 'nagori a été installé dans {path}.',
        installedNeedsPath:
          'nagori a été installé dans {path}. Ajoutez le répertoire ci-dessous à votre PATH pour l’utiliser.',
        notOnPath:
          '{dir} n’est pas encore dans votre PATH. Ajoutez cette ligne à votre profil de shell (par ex. ~/.zshrc), puis ouvrez un nouveau terminal :',
        pathExport: 'export PATH="$HOME/.local/bin:$PATH"',
        unavailable:
          'La CLI fournie n’est incluse qu’avec l’application empaquetée, pas avec les builds de développement.',
        unsupported:
          'L’installation en un clic n’est pas disponible sur cette plateforme. Copiez l’exécutable nagori fourni dans un répertoire de votre PATH.',
      },
    },
    appearance: {
      paletteSection: 'Palette',
      locale: 'Langue',
      theme: 'Thème',
      themeOptions: {
        system: 'Système',
        light: 'Clair',
        dark: 'Sombre',
      },
      recentOrder: 'Ordre de l’historique',
      recentOrderOptions: {
        by_recency: 'Plus récents',
        by_use_count: 'Plus utilisés',
      },
    },
    integration: {
      autoLaunch: 'Lancer à la connexion',
      menuBar: 'Afficher l’icône dans la barre d’état',
      menuBarMacos: 'Afficher dans la barre des menus',
      menuBarRequired:
        'Aucun raccourci global ne peut ouvrir la palette pour le moment : l’icône reste donc affichée pour revenir à Nagori. Définissez un raccourci fonctionnel pour la masquer.',
      clearOnQuit: 'Effacer l’historique non épinglé à la fermeture',
      clearOnQuitHelp:
        'À la fermeture de l’application, toutes les entrées non épinglées sont supprimées. Les épinglées sont conservées.',
    },
    display: {
      rowCount: 'Lignes visibles',
      rowCountHelp: 'Nombre maximum de lignes de résultats avant le défilement (3–20).',
      palettePosition: 'Où s’ouvre la palette',
      palettePositionHelp:
        'Près du pointeur place l’élément le plus récent sous la souris ; le centre est toujours au même endroit ; la dernière position déplacée rouvre la palette là où vous l’avez glissée sur cet écran.',
      palettePositionOptions: {
        center: 'Centre de l’écran',
        pointer: 'Près du pointeur',
        last: 'Dernière position déplacée',
      },
      paletteLayout: 'Disposition de la palette',
      paletteLayoutCompactNote:
        'Marquez une pause sur une ligne pour afficher un aperçu flottant à côté de la liste.',
      paletteLayoutOptions: {
        split: 'Standard',
        compact: 'Compact',
      },
    },
    hotkeys: {
      paletteHeading: 'Raccourcis de la palette',
      secondaryHeading: 'Raccourcis globaux',
      secondaryHelp: 'S’exécutent sans ouvrir la palette.',
      placeholder: 'Définir le raccourci',
      recordingHint: 'Appuyez sur la combinaison…',
      recordingCancelHint: 'Échap pour annuler',
      clearAriaLabel: 'Effacer le raccourci',
      defaultMarker: 'Par défaut',
      notSet: 'Non défini',
      off: 'Désactivé',
      reset: 'Réinitialiser',
      fieldAriaLabel: 'Raccourci pour {action}',
      restoreDefault: 'Rétablir la valeur par défaut pour {action}',
      removeShortcut: 'Supprimer le raccourci pour {action}',
      disableShortcut: 'Désactiver {action}',
      conflict: '{key} est déjà utilisé par « {action} ».',
      typingKey:
        '{key} seul saisit du texte dans le champ de recherche. Ajoutez une touche de modification.',
      paletteActions: {
        'select-next': 'Élément suivant (touche supplémentaire)',
        'select-previous': 'Élément précédent (touche supplémentaire)',
        pin: 'Épingler / désépingler l’élément',
        'keep-open': 'Garder la palette ouverte',
        'open-actions': 'Ouvrir / fermer les actions rapides',
        'multi-select': 'Ajouter à / retirer de la sélection',
        delete: 'Supprimer l’élément',
        'paste-as-plain': 'Coller au format…',
        'copy-without-paste': 'Copier dans le presse-papiers',
        clear: 'Effacer la recherche',
        'open-preview': 'Basculer l’aperçu étendu',
      },
      copyAsAction: 'Copier au format…',
      secondaryActions: {
        'repaste-last': 'Recoller l’élément le plus récent',
      },
    },
    updates: {
      legend: 'Mises à jour',
      currentVersion: 'Version actuelle',
      currentVersionUnavailable: 'Non disponible',
      autoCheck: 'Vérifier automatiquement les mises à jour',
      channel: 'Canal',
      checkNow: 'Vérifier',
      checking: 'Vérification…',
      upToDate: 'Vous utilisez la dernière version.',
      available: 'Mise à jour disponible : {version}',
      availableManual:
        'Mise à jour disponible : {version}. Votre mode d’installation ne permet pas la mise à jour en place — téléchargez la nouvelle build depuis GitHub.',
      viewRelease: 'Voir la version',
      downloadManual: 'Télécharger depuis GitHub',
      installAndRestart: 'Installer et redémarrer',
      installHelp:
        'Télécharge la mise à jour, vérifie sa signature, remplace Nagori puis le redémarre.',
      installHelpMacos:
        'macOS traite chaque mise à jour comme une nouvelle app : vous devrez peut-être autoriser à nouveau le collage automatique dans Réglages Système pour continuer à l’utiliser.',
      downloading: 'Téléchargement de la mise à jour…',
      downloadingProgress: 'Téléchargement de la mise à jour… {percent} %',
      installingUpdate: 'Installation de la mise à jour — Nagori va redémarrer.',
      installChanged: 'La mise à jour disponible a changé. Recherchez à nouveau les mises à jour.',
      installInProgress: "Une mise à jour est déjà en cours d'installation.",
    },
    capabilities: {
      legend: 'Capacités de la plateforme',
      help: 'Ce que Nagori peut utiliser sur votre système d’exploitation actuel. Les fonctionnalités marquées « Autorisation requise » deviennent disponibles une fois l’accès accordé dans les réglages système de votre OS.',
      platform: 'Plateforme',
      tier: 'Niveau',
      statuses: {
        available: 'Disponible',
        unsupported: 'Non pris en charge',
        requiresPermission: 'Autorisation requise',
        requiresExternalTool: 'Outil externe',
        experimental: 'Expérimental',
      },
      rows: {
        captureText: 'Capturer le texte',
        captureImage: 'Capturer l’image',
        captureFiles: 'Capturer les fichiers',
        writeText: 'Écrire le texte',
        writeImage: 'Écrire l’image',
        clipboardMultiRepresentationWrite: 'Réécriture multi-représentation',
        autoPaste: 'Collage automatique',
        globalHotkey: 'Raccourci global',
        frontmostApp: 'Application au premier plan',
        permissionsUi: 'Interface des autorisations',
        updateCheck: 'Vérification des mises à jour',
        previewQuickLook: 'Aperçu (Quick Look)',
      },
    },
  },
  keybindings: {
    selectNext: 'Résultat suivant',
    selectPrev: 'Résultat précédent',
    selectFirst: 'Aller au premier',
    selectLast: 'Aller au dernier',
    confirm: 'Coller la sélection',
    openActions: 'Ouvrir les actions rapides',
    togglePin: 'Épingler / désépingler',
    delete: 'Supprimer',
    openSettings: 'Ouvrir les paramètres',
    close: 'Fermer',
    clearHistory: 'Effacer l’historique',
    selectAll: 'Tout sélectionner',
    extendNext: 'Étendre la sélection vers le bas',
    extendPrev: 'Étendre la sélection vers le haut',
    quickLook: 'Coup d’œil',
  },
  time: {
    justNow: 'à l’instant',
    minutesAgo: (n: number): string => (n <= 1 ? 'il y a 1 min' : `il y a ${n} min`),
    hoursAgo: (n: number): string => (n <= 1 ? 'il y a 1 h' : `il y a ${n} h`),
    daysAgo: (n: number): string => (n <= 1 ? 'il y a 1 j' : `il y a ${n} j`),
  },
  errors: {
    unknown: 'Erreur inconnue.',
    storage: 'Erreur de stockage.',
    search: 'Erreur de recherche.',
    platform: 'Erreur de plateforme.',
    permission: 'Autorisation manquante.',
    ai: 'Erreur d’action rapide.',
    policy: 'Action bloquée par la stratégie.',
    notFound: 'Introuvable.',
    invalidInput: 'Entrée invalide.',
    unsupported: 'Non pris en charge sur cette plateforme.',
    configuration:
      'Erreur de configuration. Il s’agit d’un défaut de build — veuillez le signaler.',
    internal: 'Une erreur est survenue. Veuillez réessayer.',
    forbidden: 'Indisponible pour cette entrée.',
    paste: 'Échec du collage automatique. Copié — collez manuellement.',
  },
  locales: {
    system: 'Système (suivre l’OS)',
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
    titleWelcome: 'Bienvenue dans Nagori',
    titleManage: 'Collage automatique',
    later: 'Plus tard',
    done: 'Terminé',
    copyOnlyNote: 'Sans cette autorisation, Nagori copie l’élément et vous le collez avec ⌘V.',
    bannerTitle: 'Faites glisser l’icône ci-dessus dans la liste des Réglages Système',
    bannerNote: 'Si Nagori y figure déjà, activez son interrupteur.',
    manualToggle: 'Configurer sans faire glisser',
    manualSteps:
      'Cliquez sur + sous la liste des Réglages Système, choisissez Nagori dans Applications, puis cliquez sur Ouvrir.',
    manualPath: (pane) => `Réglages Système → Confidentialité et sécurité → ${pane}`,
    panes: {
      accessibilityList: 'Accessibilité',
      protectionOverride: 'Ignorer les protections du système et des apps',
    },
    autoPasteTitle: 'Collage automatique',
    autoPasteDescription: 'Colle l’élément choisi directement dans l’app que vous utilisez.',
    checklistLabel: 'Étapes de configuration',
    stepDone: 'Terminé',
    steps: {
      open: (pane) => `Ouvrez « ${pane} » dans Réglages Système`,
      addApp: 'Cliquez sur + sous la liste, choisissez « Choisir une app… » et ajoutez Nagori',
      addAppDetail: 'Sélectionnez Nagori dans Applications et cliquez sur Ouvrir.',
      chooseApps: 'Choisissez les apps où coller',
      chooseAppsDetail:
        'Utilisez « Choisir des apps » et réglez chaque app sur « Toujours ». N’activez « Contrôler l’ensemble de votre Mac et toutes les apps » que pour l’autoriser partout. Les apps réglées sur « Demander d’abord » reçoivent seulement une copie.',
      checkPerApp: 'Vérifiez chaque app où coller',
      checkPerAppDetail:
        'Nagori ne distingue pas « Toujours » de « Demander d’abord ». Si les apps où vous collez sont réglées sur « Toujours », rien d’autre n’est nécessaire. Inutile d’activer « Contrôler l’ensemble de votre Mac et toutes les apps ».',
      dragIntoList: 'Faites glisser l’icône ci-dessus dans la liste',
      dragIntoListDetail:
        'Si le glisser est difficile, cliquez sur + sous la liste et choisissez Nagori.',
      switchOn: 'Activez l’interrupteur de Nagori',
    },
    allow: 'Autoriser…',
    checking: 'Vérification…',
    granted: 'Autorisé',
    limited: 'Autorisé par app',
    limitedNote:
      'Le collage automatique fonctionne dans les apps réglées sur « Toujours ». Celles réglées sur « Demander d’abord » reçoivent seulement une copie.',
    changeApps: 'Modifier les apps…',
    unknown: 'Vérification impossible',
    recheck: 'Vérifier à nouveau',
    retry: 'Réessayer',
    paneFailed: 'Les Réglages Système ne se sont pas ouverts. Ouvrez :',
    paneClosed: 'Les Réglages Système ont été fermés.',
    reopen: 'Ouvrir les Réglages Système',
    timedOut: 'L’autorisation n’est pas encore activée.',
    shortcutTitle: 'Ouvrir la palette',
    shortcutSet: 'Définir un raccourci…',
    shortcutChange: 'Modifier…',
    windowLabel: 'Autorisations',
  },
  toasts: {
    autoPasteFailedTitle: 'Échec du collage automatique',
    autoPasteFailedFallback: 'Échec du collage automatique.',
    hotkeyRegisterFailedTitle: 'Raccourci indisponible',
    hotkeyRegisterFailedFallback: 'Échec de l’enregistrement du raccourci global configuré.',
    openSettings: 'Paramètres',
    dismiss: 'Fermer',
    accessibilityGrantedTitle: 'Le collage automatique est prêt',
  },
};

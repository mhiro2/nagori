import { joinCounts } from '../joinCounts';
import type { Messages } from './en';

export const es: Messages = {
  palette: {
    placeholder: 'Buscar en el historial…',
    searchLabel: 'Buscar en el historial del portapapeles',
    resultsLabel: 'Historial del portapapeles',
    searching: 'Buscando…',
    resultCount: (count: number): string =>
      count === 1 ? '1 resultado' : `${count.toLocaleString('es')} resultados`,
    empty: 'Aún no hay historial.',
    emptyStates: {
      start: 'Copia texto para empezar el historial.',
      noMatches: 'No hay entradas que coincidan con esta búsqueda.',
      noQuickMatches:
        'La búsqueda rápida no encontró nada. Busca en todo el historial para revisar también los elementos antiguos.',
      searchFullHistory: 'Buscar en todo el historial',
      noFullHistoryMatches: 'Ningún elemento contiene este texto.',
      notInResults: '¿No está en la lista?',
      noFilterMatches: 'No hay entradas que coincidan con estos filtros.',
      capturePaused: 'La captura está pausada. Reanúdala abajo para guardar nuevas entradas.',
      retry: 'Reintentar',
      clearSearch: 'Borrar búsqueda y filtros',
    },
    fallback:
      '(Runtime de Tauri no iniciado) Los elementos copiados recientemente aparecerán aquí.',
    screenshotBadge: 'Captura',
    selectionLeftList:
      'La entrada seleccionada salió de la lista, así que no se hizo nada. Vuelve a elegir una entrada.',
    selectionChanged:
      'La selección cambió antes de poder ejecutarlo, así que no se hizo nada. Vuelve a seleccionar.',
    multiSelect: {
      start: 'Selección múltiple',
      add: 'Seleccionar',
      remove: 'Quitar de la selección',
      order: (n) => `Número ${n.toLocaleString('es')} en el texto unido`,
      notJoined: 'No se incluye en el texto unido',
      rangeStart: 'Inicio del intervalo',
    },
    combine: {
      title: (n) => `Uniendo ${n.toLocaleString('es')}`,
      result: 'Resultado',
      orderList: 'Orden de la lista',
      orderReversed: 'Invertido',
      separator: 'Separador',
      separators: {
        newline: 'Salto de línea',
        blank_line: 'Línea en blanco',
        space: 'Espacio',
      },
      leftOut: ({ images, files, masked, other }) =>
        `Sin incluir: ${joinCounts('es', ', ', [
          [images, '{n} imagen', '{n} imágenes'],
          [files, '{n} elemento de archivo', '{n} elementos de archivo'],
          [masked, '{n} elemento oculto', '{n} elementos ocultos'],
          [other, '{n} elemento de otro tipo', '{n} elementos de otro tipo'],
        ])}`,
      blocked: {
        nothing:
          'No se puede unir nada de lo seleccionado: se omiten imágenes, archivos y entradas ocultas.',
        tooLarge:
          'Unidas, estas entradas superan el límite de tamaño de un elemento. Selecciona menos.',
      },
      changed:
        'Un elemento seleccionado se editó, se ocultó o se eliminó, así que no se copió ni se pegó nada. Revisa la selección e inténtalo de nuevo.',
      truncated: (n) =>
        `Se muestran los primeros ${n.toLocaleString('es')} caracteres; copiar y pegar unen el texto completo.`,
      loading: 'Cargando el texto unido…',
    },
    pinnedSection: {
      title: 'Fijados',
      history: 'Historial',
      held: 'Las entradas fijadas seleccionadas mantienen esta sección abierta. Borra la selección para plegarla.',
      capped: (count) =>
        `Se muestran las primeras ${count.toLocaleString('es')} entradas fijadas. Busca para encontrar las demás.`,
      showAll: (count) => `Mostrar todo (${count.toLocaleString('es')} más)`,
    },
    resultLimit: {
      showing: (count: number): string =>
        `Mostrando las ${count.toLocaleString('es')} primeras entradas.`,
      showMore: 'Mostrar más',
      loadFailed: 'No se pudieron cargar más entradas.',
      reached: (count: number): string =>
        `Mostrando las ${count.toLocaleString('es')} primeras entradas. Refina la búsqueda o usa filtros para llegar a entradas más antiguas.`,
      allShown: (count: number): string => `Mostrando las ${count.toLocaleString('es')} entradas.`,
    },
    hints: {
      paste: 'Pegar',
      pasteCombined: (n) =>
        n === 1 ? 'Pegar 1 elemento' : `Pegar ${n.toLocaleString('es')} elementos`,
      copyCombinedAndReturn: (n) =>
        n === 1
          ? 'Copiar 1 elemento y volver'
          : `Copiar ${n.toLocaleString('es')} elementos y volver`,
      copyCombined: (n) =>
        n === 1 ? 'Copiar 1 elemento' : `Copiar ${n.toLocaleString('es')} elementos`,
      actions: 'Acciones',
      settings: 'Ajustes',
      preview: 'Vista previa',
      keepOpen: 'Mantener la paleta abierta',
      keepOpenOn: 'Se mantiene abierta: Esc la cierra',
    },
    filters: {
      menuLabel: 'Filtros',
      menuActive: (n) => `Filtros (${n} activos)`,
      today: 'Hoy',
      yesterday: 'Ayer',
      last7days: 'Últimos 7 días',
      last30days: 'Últimos 30 días',
      pinned: 'Fijados',
      kindText: 'Texto',
      kindUrl: 'URL',
      kindCode: 'Código',
      kindImage: 'Imagen',
      kindFiles: 'Archivos',
      dateGroup: 'Fecha',
      typeGroup: 'Tipo',
      sourceGroup: 'App de origen',
      allApps: 'Todas las apps',
      backToFilters: 'Volver a los filtros',
      searchApps: 'Buscar apps',
      noAppMatches: 'No hay apps coincidentes',
      appliedLabel: 'Filtros activos',
      remove: (label) => `Quitar filtro: ${label}`,
      clearAll: 'Quitar todos',
      retained: 'Conservados de la última vez',
    },
    clearHistory: {
      title: '¿Borrar el historial?',
      description: 'Se eliminarán todos los elementos sin fijar.',
      pinnedKept: 'Los elementos fijados se conservan.',
      undoWarning: 'Esta acción no se puede deshacer.',
      cancel: 'Cancelar',
      confirm: 'Borrar historial',
      failed: 'No se pudo borrar el historial.',
    },
    fileList: {
      more: (overflow) => `+${overflow.toLocaleString('es')}`,
      locations: (count) =>
        count === 1 ? '1 ubicación' : `${count.toLocaleString('es')} ubicaciones`,
      rowAria: ({ total, names, location }) => {
        const head = total === 1 ? names : `${total.toLocaleString('es')} archivos: ${names}`;
        return location ? `${head}, en ${location}` : head;
      },
    },
  },
  privacyOutcome: {
    secret: {
      label: 'Oculto',
      description:
        'Contiene un secreto: la vista previa lo oculta y al eliminar el elemento se borra de inmediato.',
    },
    private: {
      label: 'Privado',
      description:
        'Se trata como privado: la vista previa está oculta y las imágenes no tienen miniatura.',
    },
    blocked: {
      label: 'Bloqueado',
      description:
        'Bloqueado por una regla de privacidad: el contenido está oculto y no se puede pegar.',
    },
  },
  rankReason: {
    name: 'Nombre',
    exact: 'Exacto',
    prefix: 'Prefijo',
    substring: 'Coincidencia',
    fullText: 'Texto',
    fuzzy: 'Aprox.',
    semantic: 'Semántico',
    recent: 'Reciente',
    frequent: 'Frecuente',
    pinned: 'Fijado',
  },
  preview: {
    copy: 'Copiar',
    copied: 'Copiado',
    empty: 'Selecciona un elemento para previsualizar.',
    loading: 'Cargando vista previa…',
    retry: 'Reintentar',
    matches: {
      label: 'Coincidencias',
      count: (count: number): string =>
        count === 1 ? '1 coincidencia' : `${count.toLocaleString('es')} coincidencias`,
      position: (current: number, total: number): string =>
        `${current.toLocaleString('es')} / ${total.toLocaleString('es')}`,
      previous: 'Coincidencia anterior',
      next: 'Coincidencia siguiente',
    },
    selectedCharacters: (n) =>
      n === 1 ? '1 carácter seleccionado' : `${n.toLocaleString('es')} caracteres seleccionados`,
    details: 'Detalles',
    truncated: 'Vista previa recortada.',
    truncation: {
      headOnly: ({ shown, total }: { shown: string; total: string }): string =>
        `Se muestran los primeros ${shown} de ${total}.`,
      headAndTail: ({ elided }: { elided: string }): string =>
        `Se muestran el inicio y el final; se omiten ${elided} en el medio.`,
      elidedMatch: 'Una coincidencia de la búsqueda está en la zona omitida.',
      expand: 'Mostrar contenido completo',
      expanding: 'Cargando contenido completo…',
    },
    fields: {
      id: 'ID',
      sensitivity: 'sensibilidad',
      source: 'origen',
      size: 'tamaño',
      rank: 'rango',
      match: 'coincidencia',
    },
    additionalData: 'Otros datos del portapapeles',
    clipboardCategory: { image: 'Imagen', text: 'Texto', files: 'Archivos' },
    none: '—',
    summary: {
      lines: (count: number): string =>
        count === 1 ? '1 línea' : `${count.toLocaleString('es')} líneas`,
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
      loading: 'Cargando imagen…',
      unavailable: 'Imagen no disponible.',
      alt: 'Vista previa de imagen del portapapeles',
      recognizedText: 'Texto en la imagen',
    },
    fileList: {
      summary: (shown: number, total: number): string =>
        total === shown
          ? total === 1
            ? '1 archivo'
            : `${total.toLocaleString('es')} archivos`
          : `${shown.toLocaleString('es')} / ${total.toLocaleString('es')} archivos`,
      moreFiles: (count: number): string =>
        count === 1 ? '+1 archivo más' : `+${count.toLocaleString('es')} archivos más`,
      inFolder: (prefix: string): string => `en ${prefix}`,
      location: 'Ubicación',
      fileRowAria: ({ name, location }: { name: string; location: string | null }): string =>
        location ? `${name}, en ${location}` : name,
      thumbnailAlt: 'Imagen adjunta',
    },
    url: {
      punycodeBadge: 'punycode',
      punycodeBadgeTitle: ({ ascii }: { ascii: string }): string =>
        `Host IDN. Forma ASCII: ${ascii}`,
      openHint: 'Pulsa Enter para abrir',
      confirmTitle: '¿Abrir este enlace?',
      confirmDescription: 'El enlace se abrirá en tu navegador predeterminado.',
      confirmHostLabel: 'Sitio',
      confirm: 'Abrir',
      cancel: 'Cancelar',
      openFailed: 'No se pudo abrir el URL.',
    },
  },
  status: {
    captureOn: 'Captura activa',
    capturePaused: 'Captura en pausa',
    entryCount: (n: number): string =>
      n === 1 ? '1 elemento mostrado' : `${n.toLocaleString('es')} elementos mostrados`,
    entryCountShort: (n) => n.toLocaleString('es'),
    selectedCount: (n: number): string =>
      n === 1 ? '1 seleccionado' : `${n.toLocaleString('es')} seleccionados`,
    fullHistorySearch: 'Búsqueda en todo el historial',
    combinedCopyHint: 'Las filas copiadas se unen y se guardan como un elemento nuevo',
    clearSelection: 'Borrar selección',
    selectionLimit: (n) =>
      `Se pueden seleccionar hasta ${n.toLocaleString('es')} entradas a la vez`,
    selectionCleared: 'Selección borrada',
    autoPasteOff: 'Pegado automático desactivado — sin permiso',
    autoPasteOffShort: '⚠ Pegado automático desactivado',
    autoPasteOffAria:
      'Pegado automático desactivado: permítelo en Ajustes del Sistema. Configurar el pegado automático.',
    pasteDiagnostics: {
      label: '⚠ Falló el pegado automático',
      toolFallback: 'la herramienta de pegado',
      notice: {
        copiedNotPasted: 'Copiado, pero no pegado',
        nothingPasted: 'No se pegó nada',
      },
      hint: {
        accessibilityMissing:
          'El pegado automático necesita permiso en Ajustes del Sistema. Copiado — pega manualmente.',
        toolMissing: ({ tool }) =>
          `Falló el pegado automático: ${tool} no está instalado. Copiado — instala ${tool} o pega manualmente.`,
        timeout:
          'El pegado automático agotó el tiempo de espera; el compositor puede estar ocupado. Copiado — pega manualmente o reintenta.',
        synthUnsupported:
          'El pegado automático no está disponible en esta plataforma. Copiado — pega manualmente.',
        previousAppLost:
          'Pegado automático omitido: no se pudo volver a la app de origen. Copiado — pega manualmente.',
        clipboardChanged:
          'Pegado automático cancelado: el portapapeles cambió después de copiar, así que no se pegó nada. Copia de nuevo.',
        targetNotAllowed:
          'No se pegó: el pegado automático no está permitido en esta app. Copiado — pulsa ⌘V o añade la app en Ajustes del Sistema.',
        unknown: 'Falló el pegado automático. Copiado — pega manualmente.',
      },
    },
    captureSkipped: {
      label: '⚠ Copia no guardada',
      otp: 'La última copia parecía un código de un solo uso y no se guardó.',
      secret: 'La última copia se clasificó como información confidencial y no se guardó.',
      passwordManagerExtension:
        'La última copia procedía de una extensión de navegador de un gestor de contraseñas y no se guardó.',
    },
  },
  actionMenu: {
    title: 'Acciones rápidas',
    close: 'Cerrar',
    back: 'Volver a las acciones',
    original: 'Original',
    originalPartial: 'Mostrado en parte',
    actions: {
      SummarizeFirstSentence: 'Resumir (primera frase)',
      FormatJson: 'Formatear JSON',
      ExtractTasks: 'Extraer tareas',
      RedactSecrets: 'Ocultar secretos',
    },
    aiActions: {
      Summarize: 'Resumir',
      Translate: 'Traducir',
      Rewrite: 'Reescribir',
      FormatMarkdown: 'Formatear como Markdown',
      ExtractTasks: 'Organizar tareas',
      ExplainCode: 'Explicar código',
    },
    translateTo: 'Traducir a',
    translationLanguageMissing:
      'macOS no tiene un idioma necesario para esta traducción. Descárgalo en Ajustes del Sistema → General → Idioma y región → Idiomas de traducción.',
    aiBadge: 'IA',
    aiCancel: 'Cancelar',
    aiUnavailable: 'Las acciones de IA no están disponibles en este momento.',
    aiChecking: 'Comprobando si las acciones de IA están disponibles…',
    aiDisabled: 'Las acciones de IA están desactivadas en Ajustes.',
    aiPreparing: 'El modelo en el dispositivo aún se está preparando. Inténtalo en breve.',
    aiLanguageUnsupported: 'Las acciones de IA aún no admiten este idioma.',
    notApplicable: {
      image: 'Las acciones no se aplican a imágenes.',
      fileList: 'Las acciones no se aplican a archivos.',
      url: 'Esta acción no se aplica a las URL.',
    },
    aiRemediation: {
      'ai.unavailable.apple_intelligence_not_enabled':
        'Activa Apple Intelligence en Ajustes del sistema para usar acciones de IA.',
      'ai.unavailable.device_not_eligible':
        'Este Mac no es compatible con Apple Intelligence (se requiere Apple silicon).',
      'ai.unavailable.model_not_ready':
        'El modelo en el dispositivo aún se está descargando. Inténtalo de nuevo en breve.',
      'ai.unavailable.asset_missing': 'Un recurso necesario en el dispositivo no está disponible.',
      'ai.unavailable.rate_limited':
        'El modelo en el dispositivo está ocupado. Inténtalo de nuevo en breve.',
    },
    tauriRequired: 'Las acciones rápidas requieren el runtime de Tauri.',
    generating: 'Generando…',
    working: 'Procesando…',
    done: 'Listo',
    resultTitle: 'Resultado',
    copyResult: 'Copiar',
    copyFailed: 'No se pudo copiar el resultado.',
    saveFailed: 'No se pudo guardar el resultado.',
    copied: 'Copiado',
    saveResult: 'Guardar como nueva entrada',
    saved: 'Guardado',
    previousResult: 'Resultado anterior',
    pasteResult: 'Pegar',
    pasteFailed: 'No se pudo pegar el resultado.',
    nameEntry: 'Nombrar…',
    editText: 'Editar texto',
    extractText: 'Extraer texto',
    notReadable: 'Las imágenes enmascaradas no se leen.',
    noTextFound: 'No se encontró texto en esta imagen.',
    imageOnly: 'Solo se puede extraer texto de imágenes.',
    notEditable: 'Los elementos enmascarados no se pueden editar.',
    editResult: 'Editar',
    editorLabel: 'Texto del resultado editable',
    updateEntry: 'Actualizar elemento',
    updated: 'Actualizado',
    updateFailed: 'No se pudo actualizar el elemento:',
    updateChanged:
      'Ha cambiado desde que lo abriste. Guarda tu texto como nueva entrada o vuelve a abrir el editor para partir del texto actual.',
    fillTemplate: 'Rellenar campos…',
    fillForm: {
      title: 'Rellenar campos',
      hint: 'Cada {{campo}} se pide una vez y se rellena en todos los lugares donde aparece. El elemento fijado no cambia y el texto rellenado no se guarda.',
      fill: 'Rellenar',
      cancel: 'Cancelar',
      noFields: 'Este elemento fijado no tiene campos {{campo}} que rellenar.',
      tooLarge: 'El texto rellenado supera el tamaño máximo de un elemento.',
      tooManyFields: (n) => `Este elemento fijado tiene más de ${n} campos distintos que rellenar.`,
    },
    nameForm: {
      title: 'Nombrar este elemento',
      name: 'Nombre',
      aliases: 'También se encuentra con',
      aliasesHint: 'Separa las palabras con comas.',
      save: 'Guardar nombre',
      remove: 'Quitar nombre',
      cancel: 'Cancelar',
      pinNote: 'Nombrar un elemento también lo fija.',
    },
  },
  pastePicker: {
    pasteTitle: 'Pegar como',
    copyTitle: 'Copiar como',
    noAlternative: 'No hay otro formato',
    optionsFailed: 'No se cargaron los formatos',
    keepOriginal: 'Mantener formato original',
    categories: {
      files: 'Archivos',
      image: 'Imagen',
      plainText: 'Texto sin formato',
      html: 'Texto con formato',
      richText: 'Texto con formato',
    },
    descriptions: {
      original: 'Conserva todos los formatos de la copia',
      files: 'Los archivos en sí, como desde el gestor de archivos',
      image: 'La imagen, para editores de imágenes y chats',
      plainText: 'Solo texto, sin fuentes, enlaces ni diseño',
      html: 'Conserva enlaces, negritas y listas',
      richText: 'Conserva fuentes y estilos, para procesadores de texto',
    },
    keys: {
      select: 'Seleccionar',
      paste: 'Pegar',
      copy: 'Copiar',
      cancel: 'Cancelar',
    },
  },
  contextMenu: {
    label: 'Acciones del elemento',
    paste: 'Pegar',
    copy: 'Copiar',
    pasteAs: 'Pegar como…',
    copyAndReturn: 'Copiar y volver',
    copyAs: 'Copiar como…',
    pin: 'Fijar',
    unpin: 'Desfijar',
    addToSelection: 'Seleccionar',
    removeFromSelection: 'Quitar de la selección',
    clearSelection: 'Borrar selección',
    deleteCount: (n) => `Eliminar (${n.toLocaleString('es')})`,
    actions: 'Acciones…',
    delete: 'Eliminar',
  },
  settings: {
    title: 'Ajustes',
    backToPalette: 'Volver a la paleta',
    loading: 'Cargando…',
    statusSaving: 'Guardando…',
    statusError: 'Cambios sin guardar ({error})',
    tauriRequired: 'Guardar los ajustes requiere el runtime de Tauri.',
    moreInfo: 'Más información',
    unitMib: 'MiB',
    tabs: {
      general: 'General',
      appearance: 'Apariencia',
      shortcuts: 'Atajos',
      privacy: 'Privacidad',
      ai: 'IA',
      cli: 'CLI',
      advanced: 'Avanzado',
    },
    nav: {
      label: 'Páginas de ajustes',
      pageSelect: 'Página',
    },
    general: {
      recordingSection: 'Historial y pegado',
      startupSection: 'Inicio y visibilidad',
      autoPastePermissionNeeded:
        'Permítelo en Ajustes del Sistema para usarlo. Copiar funciona sin él.',
      autoPastePermissionGrant: 'Permitir…',
      autoPastePermissionUnknown: 'No se pudo comprobar el permiso.',
      autoPasteLimited:
        'El pegado automático funciona en las apps en “Siempre”. Las apps en “Preguntar primero” solo reciben una copia.',
      autoPasteChangeApps: 'Cambiar apps…',
      autoPastePermissionRecheck: 'Volver a comprobar',
      autoPasteToolNeeded:
        'El pegado automático en Wayland usa la herramienta wtype. Instálala con tu gestor de paquetes.',
    },
    shortcuts: {
      openPaletteSection: 'Abrir la paleta',
    },
    advanced: {
      pasteSection: 'Pegado',
    },
    ai: {
      enabled: 'Acciones de IA',
      enabledHelp: 'Resume, traduce y reescribe el texto que copies.',
      usage: {
        label: 'Cómo se usa',
        open: (keys) =>
          `Elige un texto del historial y abre las acciones con ${keys} o con el botón derecho.`,
        openByMenu: (menu) => `Haz clic derecho en un texto del historial y elige «${menu}».`,
        actions: {
          Summarize: 'acorta un texto largo',
          Translate: 'lo pasa a otro idioma',
          Rewrite: 'mejora la redacción',
        },
      },
      dataHandling: {
        label: 'Tratamiento de los datos',
        items: [
          'La IA se ejecuta en este Mac.',
          'El texto copiado no se envía a ningún sitio.',
          'Los modelos y datos de idioma necesarios se descargan de Apple.',
          'Al traducir, Apple puede recibir datos de uso, sin el texto.',
        ],
      },
      otherSection: 'Otros',
      advanced: 'Ajustes avanzados',
      allowStreaming: 'Transmitir los resultados a medida que se generan',
      allowStreamingHelp:
        'Muestra la salida parcial mientras el modelo escribe. Desactívalo para ver solo el resultado final.',
      semanticIndex: 'Índice para buscar por significado',
      semanticIndexHelp: 'Ninguna búsqueda lo usa todavía. Solo crea el índice.',
      semanticIndexStorage:
        'Guarda en la base de datos local valores numéricos calculados en este dispositivo a partir de tus elementos. Al desactivarlo se detiene la creación; lo ya creado permanece.',
      semanticIndexAcPowerOnly: 'Crear solo con corriente',
      semanticIndexAcPowerOnlyHelp: 'Espera mientras se usa la batería para ahorrar energía.',
      imageTextIndex: 'Buscar texto en imágenes',
      imageTextIndexHelp: 'Encuentra capturas de pantalla del historial por el texto que muestran.',
      imageTextIndexDetails: (extract) => [
        'Es independiente de las acciones de IA. El texto se reconoce en este Mac.',
        'El texto que parece confidencial se guarda oculto, y su imagen no se muestra.',
        'Al desactivarlo se borra el texto reconocido; las imágenes se conservan.',
        `«${extract}», en las acciones de una imagen, funciona en ambos casos.`,
      ],
      semanticIndexRebuild: 'Reconstruir índice',
      semanticIndexStatus: 'Estado del índice',
      semanticIndexProgress: ({ percent, indexed, total, pending }) =>
        `${percent}% (${indexed.toLocaleString('es')} / ${total.toLocaleString('es')}, ${pending.toLocaleString('es')} pendientes)`,
      semanticIndexStateReady: 'Actualizado',
      semanticIndexStateIndexing: 'Indexando…',
      semanticIndexStatePaused: 'Esperando la corriente',
      semanticIndexStateUnavailable:
        'Ahora no se puede crear. Puede que falte el modelo del dispositivo o que aún se esté descargando.',
      semanticIndexStateUnsupported: 'No compatible con este dispositivo',
      textActions: 'Resumir y reescribir',
      textActionsHelp: 'Activa Apple Intelligence en Ajustes del Sistema.',
      statusAvailable: 'Disponible',
      statusSupported: 'Compatible',
      statusUnavailable: 'No disponible',
      statusUnsupported: 'No compatible con este Mac',
      statusNeedsSetup: 'Requiere configuración',
      statusDisabled: 'Desactivado',
      statusChecking: 'Comprobando…',
      statusUnknown: 'No se pudo comprobar',
    },
    capture: {
      captureKinds: 'Tipos de captura',
      captureKindsHelp: 'Los tipos desactivados no se guardan.',
      captureKindOptions: {
        text: 'Texto',
        url: 'URL',
        code: 'Código',
        image: 'Imagen',
        fileList: 'Archivos',
        richText: 'Texto enriquecido',
        unknown: 'Desconocido',
      },
      enabled: 'Registrar el historial',
      autoPaste: 'Pegado automático',
      autoPasteHelp: 'Pega el elemento elegido en la app que estabas usando.',
      pasteFormatDefault: 'Formato de pegado por defecto',
      pasteFormatOptions: {
        preserve: 'Conservar',
        plain_text: 'Texto sin formato',
      },
      hotkey: 'Atajo global',
    },
    retention: {
      maxCount: 'Máximo de elementos',
      section: 'Límites del historial',
      sectionHelp:
        'Lo que supere un límite se elimina empezando por lo más antiguo, incluido lo ya guardado. Lo fijado se conserva siempre.',
      maxDays: 'Retención (días)',
      maxDaysPlaceholder: '0 = ilimitado',
      maxDaysHelp: '0 = sin caducidad',
      maxTotalBytes: 'Límite total de almacenamiento',
      maxTotalBytesPlaceholder: '0 = ilimitado',
      maxTotalBytesHelp: '0 = sin límite. Lo fijado no cuenta.',
      pasteDelayMs: 'Retardo de pegado (ms)',
    },
    privacy: {
      appDenylistPatterns: 'Apps que se excluyen',
      appDenylistPatternsExample: 'Ejemplo: Slack o com.example.app',
      regexDenylist: 'Patrones que se excluyen',
      regexDenylistExample: 'Ejemplo: INTERNAL-\\d+',
      exclusionNone: 'Ninguno',
      exclusionCount: (count) =>
        count === 1 ? '1 entrada' : `${count.toLocaleString('es')} entradas`,
      exclusionErrors: (count) =>
        count === 1 ? '1 error' : `${count.toLocaleString('es')} errores`,
      exclusionEdit: 'Editar',
      exclusionDone: 'Listo',
      secretHandling: 'Al detectarla',
      secretHandlingOptions: {
        block: 'No guardar',
        store_redacted: 'Guardar enmascarado (predeterminado)',
        store_full: 'Guardar tal cual',
      },
      secretHandlingDescriptions: {
        block: 'El elemento entero queda fuera del historial.',
        store_redacted:
          'Guarda el elemento con la parte detectada enmascarada. Si no queda nada más, no se guarda.',
        store_full: 'Guarda el original y lo enmascara en la lista y la vista previa.',
      },
      secretDetection: {
        label: 'Qué se puede detectar',
        items: [
          'Claves de API y tokens de acceso (AWS, GitHub)',
          'Ajustes con una contraseña, un token o una clave (password=…, api_key: …)',
          'Tokens de inicio de sesión (JWT)',
          'Claves privadas (PEM, PuTTY)',
          'Números de tarjeta de crédito',
        ],
        note: 'No se puede detectar toda la información sensible. No se detectan contraseñas sueltas, nombres, direcciones, teléfonos ni correos electrónicos.',
        images:
          'Si aparece en el texto de una imagen, la imagen se conserva pero se oculta, elijas lo que elijas.',
      },
      secretExamples: {
        label: 'Comparar con un ejemplo',
        copied: 'Copiado (inventado):',
        option: 'Opción',
        stored: 'Queda en el historial',
        nothing: 'Nada',
        maskedOnScreen: 'enmascarado en pantalla',
        note: 'El historial no se cifra, elijas lo que elijas.',
      },
      appDenylistPasswordManagers: 'Bloquear gestores de contraseñas',
      appDenylistPasswordManagersHelp:
        'Descarta las capturas de los gestores de contraseñas incluidos (1Password, Bitwarden, KeePassXC, Apple Passwords) usando identificadores exactos de app. El preset es fijo y no editable. Recomendado; déjalo activado salvo que necesites pegar activamente desde un gestor de contraseñas vía el portapapeles. En macOS también se descartan las copias de las extensiones de Chrome de 1Password, Bitwarden y LastPass cuando el navegador las identifica como origen.',
      appDenylistPresetLoading: 'Cargando la lista de gestores de contraseñas…',
      appDenylistPresetFailed:
        'No se pudo cargar la lista de gestores de contraseñas, así que esta protección aún no se puede activar.',
      appDenylistPresetRetry: 'Reintentar',
      appDenylistPatternsHelp:
        'Una subcadena por línea: se descartan las capturas cuyo nombre de app de origen, bundle ID o ruta de ejecutable contengan alguna (sin distinguir mayúsculas/minúsculas). Usa esta lista para apps fuera del preset, por ejemplo Dashlane, LastPass o herramientas internas.',
      appDenylistUnsupported:
        'Tu sesión de escritorio no expone la app en primer plano, por lo que el bloqueo por app no coincidiría con nada. Usa «Patrones que se excluyen», más abajo, o «Tipos de captura» en General para limitar lo que se captura.',
      regexDenylistHelp:
        'Un patrón por línea (p. ej. INTERNAL-\\d+). Las coincidencias se descartan antes de llegar al historial. Cada patrón debe tener menos de 256 bytes (UTF-8) y un máximo de 3 niveles de paréntesis ( ) sin escapar; divide las reglas complejas en varias líneas en lugar de anidar grupos.',
      otpDetection: 'Detectar códigos de un solo uso',
      otpDetectionHelp:
        'Trata un elemento formado solo por un número de 6 a 8 dígitos como código de un solo uso y nunca lo guarda, elijas lo que elijas abajo para la información sensible.',
      storeFullWarning:
        'Los secretos se guardan sin cifrar, tal como se copiaron. Quien pueda leer tus archivos o sus copias de seguridad podrá leerlos.',
      storeFullConfirm: {
        title: '¿Almacenar los secretos en texto plano?',
        body: 'Las claves de API, los tokens y las claves privadas se guardarán tal como se copiaron, sin enmascarar ni cifrar.',
        risk: 'La base de datos no está cifrada. Cualquiera que pueda leer el directorio de datos o sus copias de seguridad podrá recuperar los valores originales.',
        cancel: 'Cancelar',
        confirm: 'Almacenar en texto plano',
      },
      permanentDeleteOnDelete: 'Borrar del disco las entradas eliminadas de inmediato',
      permanentDeleteOnDeleteHelp:
        'Si está activado, al eliminar una entrada se borra del disco de inmediato. Si está desactivado, la entrada eliminada desaparece de la lista al instante, pero se borra del disco un poco más tarde durante la limpieza periódica. Las entradas Secret se borran siempre de inmediato. Las copias de seguridad no se ven afectadas.',
      purgeDeletedRunning: 'Borrando…',
      purgeDeletedDone: 'Se borraron del disco {count} entradas eliminadas.',
      cloudSyncTitle: 'La carpeta de datos está dentro de una carpeta sincronizada',
      cloudSyncBody: (provider) =>
        `Tu historial del portapapeles se guarda dentro de ${provider} sin cifrar, por lo que el cliente de sincronización podría subir todo tu historial a la nube. Mueve la carpeta de datos fuera de la carpeta sincronizada (o exclúyela de la sincronización) y activa el cifrado de disco completo.`,
      cloudSyncPath: 'Ubicación',
      regexDenylistAutosaveHint:
        'Los cambios se guardan automáticamente cuando se corrigen los errores de regex resaltados.',
      regexErrors: {
        lineLabel: 'Línea {line}:',
        tooLong:
          'demasiado largo ({bytes} bytes > {limit}). Divide el patrón en varias líneas o elimina alternativas sin usar.',
        tooNested:
          'anidamiento de paréntesis {depth} supera el límite de {limit}. Aplana los grupos (usa (?: … ) una sola vez) o divide en varias líneas.',
        invalidSyntax:
          'sintaxis de regex inválida: {error}. Escapa los metacaracteres literales con \\\\ o reescribe el patrón.',
        empty: 'entrada vacía: elimina la línea en blanco o escribe un patrón.',
      },
      exclusionSection: 'Qué no se registra',
      sensitiveSection: 'Tratamiento de la información sensible',
      sensitiveSectionHelp:
        'Detecta información con formatos conocidos, como claves de API, contraseñas en ajustes, claves privadas y números de tarjeta.',
      exclusionSectionHelp:
        'Se aplica a las copias nuevas. Los elementos ya guardados permanecen hasta que los elimines.',
      deletionSection: 'Borrado del historial',
      deletionSectionHelp:
        'Al eliminar un elemento desaparece de la lista al instante. Los que contienen secretos se borran también del disco en ese momento; los demás, un poco después, salvo que elijas otra cosa abajo.',
      purgeDeletedLabel: 'Borrar del disco los elementos eliminados',
      purgeDeletedButton: 'Borrar ahora',
      appDenylistPatternsShort: 'Un nombre de app, ID de paquete o parte de ruta por línea.',
      regexDenylistShort:
        'Una expresión regular por línea. El contenido que coincida no se guarda.',
    },
    cli: {
      ipcEnabled: 'Permitir conexiones desde la CLI',
      install: {
        legend: 'Herramienta de línea de comandos',
        help: 'Instala la herramienta de línea de comandos `nagori` incluida en ~/.local/bin para buscar y pegar el historial desde una terminal.',
        button: 'Instalar la CLI de nagori',
        reinstall: 'Reinstalar',
        installing: 'Instalando…',
        statusInstalled: 'nagori está enlazado en {path}.',
        statusNotInstalled: 'La herramienta de línea de comandos nagori aún no está instalada.',
        installed: 'nagori se instaló en {path}.',
        installedNeedsPath:
          'nagori se instaló en {path}. Añade el directorio de abajo a tu PATH para usarlo.',
        notOnPath:
          '{dir} aún no está en tu PATH. Añade esta línea a tu perfil de shell (p. ej. ~/.zshrc) y abre una terminal nueva:',
        pathExport: 'export PATH="$HOME/.local/bin:$PATH"',
        unavailable:
          'La CLI incluida solo viene con la app empaquetada, no con las compilaciones de desarrollo.',
        unsupported:
          'La instalación con un clic no está disponible en esta plataforma. Copia el ejecutable nagori incluido a un directorio de tu PATH.',
      },
    },
    appearance: {
      paletteSection: 'Paleta',
      locale: 'Idioma',
      theme: 'Tema',
      themeOptions: {
        system: 'Sistema',
        light: 'Claro',
        dark: 'Oscuro',
      },
      recentOrder: 'Orden del historial',
      recentOrderOptions: {
        by_recency: 'Más recientes',
        by_use_count: 'Más usados',
      },
    },
    integration: {
      autoLaunch: 'Iniciar al iniciar sesión',
      menuBar: 'Mostrar icono en la bandeja',
      menuBarMacos: 'Mostrar en la barra de menús',
      menuBarRequired:
        'Ahora mismo ningún atajo global puede abrir la paleta, así que el icono de bandeja sigue visible como forma de volver a Nagori. Configura un atajo que funcione para ocultarlo.',
      clearOnQuit: 'Borrar historial no fijado al salir',
      clearOnQuitHelp:
        'Al salir de la aplicación se eliminan todas las entradas no fijadas. Las entradas fijadas se conservan.',
    },
    display: {
      rowCount: 'Filas visibles',
      rowCountHelp: 'Número máximo de filas de resultados antes de desplazarse (3–20).',
      palettePosition: 'Dónde se abre la paleta',
      palettePositionHelp:
        'Junto al puntero deja la entrada más reciente bajo el ratón; el centro es siempre el mismo lugar; donde la moviste por última vez la abre donde la arrastraste en esa pantalla.',
      palettePositionOptions: {
        center: 'Centro de la pantalla',
        pointer: 'Junto al puntero',
        last: 'Donde la moviste por última vez',
      },
      paletteLayout: 'Diseño de la paleta',
      paletteLayoutCompactNote:
        'Detente en una fila para ver una vista previa flotante junto a la lista.',
      paletteLayoutOptions: {
        split: 'Estándar',
        compact: 'Compacto',
      },
    },
    hotkeys: {
      paletteHeading: 'Atajos de la paleta',
      secondaryHeading: 'Atajos globales',
      secondaryHelp: 'Se ejecutan sin abrir la paleta.',
      placeholder: 'Definir atajo',
      recordingHint: 'Pulsa el atajo…',
      recordingCancelHint: 'Esc para cancelar',
      clearAriaLabel: 'Borrar atajo',
      defaultMarker: 'Por defecto',
      notSet: 'Sin definir',
      off: 'Desactivado',
      reset: 'Restablecer',
      fieldAriaLabel: 'Atajo para {action}',
      restoreDefault: 'Restablecer el valor por defecto de {action}',
      removeShortcut: 'Quitar el atajo de {action}',
      disableShortcut: 'Desactivar {action}',
      conflict: '{key} ya se usa para «{action}».',
      typingKey: '{key} por sí sola escribe en el campo de búsqueda. Añade una tecla modificadora.',
      paletteActions: {
        'select-next': 'Elemento siguiente (tecla adicional)',
        'select-previous': 'Elemento anterior (tecla adicional)',
        pin: 'Fijar / desfijar elemento',
        'keep-open': 'Mantener la paleta abierta',
        'open-actions': 'Abrir / cerrar acciones rápidas',
        'multi-select': 'Añadir a / quitar de la selección',
        delete: 'Eliminar elemento',
        'paste-as-plain': 'Pegar como…',
        'copy-without-paste': 'Copiar al portapapeles',
        clear: 'Borrar búsqueda',
        'open-preview': 'Alternar vista previa ampliada',
      },
      copyAsAction: 'Copiar como…',
      secondaryActions: {
        'repaste-last': 'Volver a pegar el elemento más reciente',
      },
    },
    updates: {
      legend: 'Actualizaciones',
      currentVersion: 'Versión actual',
      currentVersionUnavailable: 'No disponible',
      autoCheck: 'Buscar actualizaciones automáticamente',
      channel: 'Canal',
      checkNow: 'Buscar',
      checking: 'Buscando…',
      upToDate: 'Estás usando la última versión.',
      available: 'Actualización disponible: {version}',
      availableManual:
        'Actualización disponible: {version}. Tu modo de instalación no admite la actualización en sitio: descarga la nueva compilación desde GitHub.',
      viewRelease: 'Ver la versión',
      downloadManual: 'Descargar desde GitHub',
      installAndRestart: 'Instalar y reiniciar',
      installHelp: 'Descarga la actualización, comprueba su firma, reemplaza Nagori y lo reinicia.',
      installHelpMacos:
        'macOS trata cada actualización como una app nueva, así que quizá debas permitir de nuevo el pegado automático en Ajustes del Sistema para seguir usándolo.',
      downloading: 'Descargando actualización…',
      downloadingProgress: 'Descargando actualización… {percent} %',
      installingUpdate: 'Instalando la actualización: Nagori se reiniciará en breve.',
      installChanged: 'La actualización disponible ha cambiado. Vuelve a buscar actualizaciones.',
      installInProgress: 'Ya se está instalando una actualización.',
    },
    capabilities: {
      legend: 'Capacidades de la plataforma',
      help: 'Lo que Nagori puede usar en tu sistema operativo actual. Las funciones marcadas como «Permiso necesario» quedan disponibles tras conceder acceso en los ajustes del sistema operativo.',
      platform: 'Plataforma',
      tier: 'Nivel',
      statuses: {
        available: 'Disponible',
        unsupported: 'No compatible',
        requiresPermission: 'Permiso necesario',
        requiresExternalTool: 'Herramienta externa',
        experimental: 'Experimental',
      },
      rows: {
        captureText: 'Capturar texto',
        captureImage: 'Capturar imagen',
        captureFiles: 'Capturar archivos',
        writeText: 'Escribir texto',
        writeImage: 'Escribir imagen',
        clipboardMultiRepresentationWrite: 'Reescritura multi-representación',
        autoPaste: 'Pegado automático',
        globalHotkey: 'Atajo global',
        frontmostApp: 'Aplicación en primer plano',
        permissionsUi: 'IU de permisos',
        updateCheck: 'Comprobación de actualizaciones',
        previewQuickLook: 'Vista previa (Quick Look)',
      },
    },
  },
  keybindings: {
    selectNext: 'Siguiente resultado',
    selectPrev: 'Resultado anterior',
    selectFirst: 'Saltar al primero',
    selectLast: 'Saltar al último',
    confirm: 'Pegar selección',
    openActions: 'Abrir acciones rápidas',
    togglePin: 'Fijar / desfijar',
    delete: 'Eliminar',
    openSettings: 'Abrir ajustes',
    close: 'Cerrar',
    clearHistory: 'Borrar historial',
    selectAll: 'Seleccionar todo',
    extendNext: 'Ampliar la selección hacia abajo',
    extendPrev: 'Ampliar la selección hacia arriba',
    quickLook: 'Vista rápida',
  },
  time: {
    justNow: 'justo ahora',
    minutesAgo: (n: number): string => (n === 1 ? 'hace 1 min' : `hace ${n} min`),
    hoursAgo: (n: number): string => (n === 1 ? 'hace 1 h' : `hace ${n} h`),
    daysAgo: (n: number): string => (n === 1 ? 'hace 1 día' : `hace ${n} días`),
  },
  errors: {
    unknown: 'Error desconocido.',
    storage: 'Error de almacenamiento.',
    search: 'Error de búsqueda.',
    platform: 'Error de plataforma.',
    permission: 'Permiso ausente.',
    ai: 'Error de acción rápida.',
    policy: 'Acción bloqueada por la política.',
    notFound: 'No encontrado.',
    invalidInput: 'Entrada no válida.',
    unsupported: 'No compatible con esta plataforma.',
    configuration: 'Error de configuración. Es un defecto de compilación — por favor, repórtalo.',
    internal: 'Algo salió mal. Inténtalo de nuevo.',
    forbidden: 'No disponible para esta entrada.',
    paste: 'Falló el pegado automático. Copiado — pega manualmente.',
  },
  locales: {
    system: 'Sistema (seguir el SO)',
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
    titleWelcome: 'Te damos la bienvenida a Nagori',
    titleManage: 'Pegado automático',
    later: 'Más tarde',
    done: 'Listo',
    copyOnlyNote: 'Sin este permiso, Nagori copia el elemento y lo pegas con ⌘V.',
    bannerTitle: 'Arrastra el icono de arriba a la lista de Ajustes del Sistema',
    bannerNote: 'Si Nagori ya está ahí, activa su interruptor.',
    manualToggle: 'Configurar sin arrastrar',
    manualSteps:
      'Pulsa + bajo la lista de Ajustes del Sistema, elige Nagori en Aplicaciones y pulsa Abrir.',
    manualPath: (pane) => `Ajustes del Sistema → Privacidad y seguridad → ${pane}`,
    panes: {
      accessibilityList: 'Accesibilidad',
      protectionOverride: 'Anulación de las protecciones del sistema y las apps',
    },
    autoPasteTitle: 'Pegado automático',
    autoPasteDescription: 'Pega el elemento elegido directamente en la app que estás usando.',
    checklistLabel: 'Pasos de configuración',
    stepDone: 'Hecho',
    steps: {
      open: (pane) => `Abre “${pane}” en Ajustes del Sistema`,
      addApp: 'Haz clic en + bajo la lista, elige “Seleccionar app…” y añade Nagori',
      addAppDetail: 'Selecciona Nagori en Aplicaciones y haz clic en Abrir.',
      chooseApps: 'Elige las apps donde pegar',
      chooseAppsDetail:
        'Usa “Seleccionar apps” y pon cada app en “Siempre”. Activa “Controlar todo el Mac y las apps” solo si lo quieres en todas. Las apps en “Preguntar primero” solo reciben una copia.',
      checkPerApp: 'Revisa cada app donde pegar',
      checkPerAppDetail:
        'Nagori no distingue “Siempre” de “Preguntar primero”. Si las apps donde pegas están en “Siempre”, no hace falta nada más. No necesitas activar “Controlar todo el Mac y las apps”.',
      dragIntoList: 'Arrastra el icono de arriba a la lista',
      dragIntoListDetail: 'Si cuesta arrastrar, haz clic en + bajo la lista y elige Nagori.',
      switchOn: 'Activa el interruptor de Nagori',
    },
    allow: 'Permitir…',
    checking: 'Comprobando…',
    granted: 'Permitido',
    limited: 'Permitido por app',
    limitedNote:
      'El pegado automático funciona en las apps en “Siempre”. Las apps en “Preguntar primero” solo reciben una copia.',
    changeApps: 'Cambiar apps…',
    unknown: 'No se pudo comprobar',
    recheck: 'Volver a comprobar',
    retry: 'Reintentar',
    paneFailed: 'No se pudieron abrir los Ajustes del Sistema. Abre:',
    paneClosed: 'Se cerraron los Ajustes del Sistema.',
    reopen: 'Abrir Ajustes del Sistema',
    timedOut: 'El permiso aún no está activado.',
    shortcutTitle: 'Abrir la paleta',
    shortcutSet: 'Definir atajo…',
    shortcutChange: 'Cambiar…',
    windowLabel: 'Permisos',
  },
  toasts: {
    autoPasteFailedTitle: 'Pegado automático fallido',
    autoPasteFailedFallback: 'El pegado automático falló.',
    hotkeyRegisterFailedTitle: 'Atajo no disponible',
    hotkeyRegisterFailedFallback: 'No se pudo registrar el atajo global configurado.',
    openSettings: 'Ajustes',
    dismiss: 'Cerrar',
    accessibilityGrantedTitle: 'El pegado automático está listo',
  },
};

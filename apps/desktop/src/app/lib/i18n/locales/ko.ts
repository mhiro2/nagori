import type { Messages } from './en';

export const ko: Messages = {
  palette: {
    placeholder: '기록 검색…',
    searchLabel: '클립보드 기록 검색',
    resultsLabel: '클립보드 기록',
    searching: '검색 중…',
    resultCount: (count: number): string => `${count.toLocaleString('ko')}건`,
    empty: '기록이 아직 없습니다.',
    emptyStates: {
      start: '텍스트를 복사하면 기록에 표시됩니다.',
      noMatches: '검색과 일치하는 항목이 없습니다.',
      noQuickMatches:
        '빠른 검색으로 찾지 못했습니다. 오래된 항목까지 찾으려면 전체 기록을 검색하세요.',
      searchFullHistory: '전체 기록 검색',
      noFullHistoryMatches: '이 텍스트를 포함한 항목이 없습니다.',
      notInResults: '목록에 없나요?',
      noFilterMatches: '필터와 일치하는 항목이 없습니다.',
      capturePaused: '캡처가 일시 중지되었습니다. 아래에서 다시 시작하세요.',
      retry: '다시 시도',
      clearSearch: '검색 및 필터 지우기',
    },
    fallback: '(Tauri 런타임이 시작되지 않음) 최근에 복사한 항목이 여기에 표시됩니다.',
    screenshotBadge: '스크린샷',
    resultLimit: {
      showing: (count: number): string =>
        `상위 ${count.toLocaleString('ko')}개 항목을 표시 중입니다.`,
      showMore: '더 보기',
      reached: (count: number): string =>
        `상위 ${count.toLocaleString('ko')}개 항목까지 표시합니다. 이전 항목은 검색어나 필터로 범위를 좁혀 찾으세요.`,
      allShown: (count: number): string =>
        `${count.toLocaleString('ko')}개 항목을 모두 표시했습니다.`,
    },
    hints: {
      paste: '붙여넣기',
      copyCombined: (n) => `목록 순서로 복사 (${n.toLocaleString('ko')})`,
      actions: '동작',
      settings: '설정',
      preview: '미리보기',
    },
    filters: {
      menuLabel: '필터',
      menuActive: (n) => `필터 (${n.toLocaleString('ko')}개 적용 중)`,
      today: '오늘',
      yesterday: '어제',
      last7days: '최근 7일',
      last30days: '최근 30일',
      pinned: '고정됨',
      kindText: '텍스트',
      kindUrl: 'URL',
      kindCode: '코드',
      kindImage: '이미지',
      kindFiles: '파일',
      dateGroup: '날짜',
      typeGroup: '유형',
      sourceGroup: '출처 앱',
      allApps: '모든 앱',
      backToFilters: '필터로 돌아가기',
      searchApps: '앱 검색',
      noAppMatches: '일치하는 앱 없음',
      appliedLabel: '적용된 조건',
      remove: (label) => `조건 해제: ${label}`,
      clearAll: '모두 해제',
      retained: '지난번 조건 유지 중',
    },
    clearHistory: {
      title: '기록을 지울까요?',
      description: '고정하지 않은 항목이 모두 삭제됩니다. 고정한 항목은 유지됩니다.',
      undoWarning: '이 작업은 되돌릴 수 없습니다.',
      dontAskAgain: '다시 묻지 않기',
      cancel: '취소',
      confirm: '지우기',
      failed: '기록을 지우지 못했습니다.',
    },
    fileList: {
      more: (overflow) => `+${overflow.toLocaleString('ko')}`,
      locations: (count) => `위치 ${count.toLocaleString('ko')}곳`,
      rowAria: ({ total, names, location }) => {
        const head = total === 1 ? names : `파일 ${total.toLocaleString('ko')}개: ${names}`;
        return location ? `${head}, ${location} 하위` : head;
      },
    },
  },
  privacyOutcome: {
    secret: {
      label: '가려짐',
      description: '비밀 정보가 있습니다. 미리 보기에서 가려지며, 삭제하면 즉시 완전히 지워집니다.',
    },
    private: {
      label: '비공개',
      description: '비공개로 취급합니다. 미리 보기가 가려지고 이미지 썸네일도 표시하지 않습니다.',
    },
    blocked: {
      label: '숨김',
      description: '개인정보 규칙으로 차단되었습니다. 내용이 숨겨지며 붙여넣을 수 없습니다.',
    },
  },
  rankReason: {
    name: '이름',
    exact: '정확',
    prefix: '접두',
    substring: '부분',
    fullText: '전문',
    fuzzy: '유사',
    semantic: '의미',
    recent: '최근',
    frequent: '자주',
    pinned: '고정',
  },
  preview: {
    copy: '복사',
    copied: '복사됨',
    empty: '미리 볼 항목을 선택하세요.',
    loading: '미리보기 불러오는 중…',
    retry: '다시 시도',
    matches: {
      label: '검색 일치',
      count: (count: number): string => `${count.toLocaleString('ko')}개 일치`,
      position: (current: number, total: number): string =>
        `${current.toLocaleString('ko')} / ${total.toLocaleString('ko')}`,
      previous: '이전 일치',
      next: '다음 일치',
    },
    details: '세부 정보',
    truncated: '미리보기가 잘렸습니다.',
    truncation: {
      headOnly: ({ shown, total }: { shown: string; total: string }): string =>
        `전체 ${total} 중 앞부분 ${shown}를 표시합니다.`,
      headAndTail: ({ elided }: { elided: string }): string =>
        `앞부분과 끝부분을 표시합니다. 중간 ${elided}는 생략했습니다.`,
      elidedMatch: '생략된 중간 영역에 검색 일치 항목이 있습니다.',
      expand: '전체 내용 보기',
      expanding: '전체 내용 불러오는 중…',
    },
    fields: {
      id: 'ID',
      sensitivity: '민감도',
      source: '출처',
      size: '크기',
      rank: '순위',
      match: '일치',
    },
    additionalData: '추가 클립보드 데이터',
    clipboardCategory: { image: '이미지', text: '텍스트', files: '파일' },
    none: '—',
    summary: {
      lines: (count: number): string => `${count.toLocaleString('ko')}줄`,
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
      loading: '이미지 불러오는 중…',
      unavailable: '이미지를 표시할 수 없습니다.',
      alt: '클립보드 이미지 미리보기',
      recognizedText: '이미지 속 텍스트',
    },
    fileList: {
      summary: (shown: number, total: number): string =>
        total === shown
          ? `${total.toLocaleString('ko')}개`
          : `${shown.toLocaleString('ko')} / ${total.toLocaleString('ko')}개`,
      moreFiles: (count: number): string => `+${count.toLocaleString('ko')}개 더`,
      inFolder: (prefix: string): string => `${prefix} 하위`,
      location: '위치',
      fileRowAria: ({ name, location }: { name: string; location: string | null }): string =>
        location ? `${name}, ${location} 하위` : name,
      thumbnailAlt: '함께 복사된 이미지',
    },
    url: {
      punycodeBadge: 'punycode',
      punycodeBadgeTitle: ({ ascii }: { ascii: string }): string =>
        `IDN 호스트입니다. ASCII 표기: ${ascii}`,
      openHint: 'Enter로 열기',
      confirmTitle: '이 링크를 열까요?',
      confirmDescription: ({ host }: { host: string }): string =>
        `기본 브라우저에서 ${host}을(를) 엽니다.`,
      confirm: '열기',
      cancel: '취소',
      openFailed: 'URL을 열 수 없습니다.',
    },
  },
  status: {
    captureOn: '캡처 켜짐',
    capturePaused: '캡처 일시 중지',
    entryCount: (n: number): string => `${n.toLocaleString('ko')}개 표시 중`,
    selectedCount: (n: number): string => `${n.toLocaleString('ko')}개 선택됨`,
    fullHistorySearch: '전체 기록 검색',
    combinedCopyHint: '복사한 내용은 합쳐서 새 항목으로 저장됩니다',
    clearSelection: '선택 해제',
    selectionCleared: '선택 해제됨',
    autoPasteOff: '자동 붙여넣기 꺼짐 — Accessibility 권한 없음',
    autoPasteOffShort: '⚠ 자동 붙여넣기 꺼짐',
    autoPasteOffSetupAria: '자동 붙여넣기 꺼짐: Accessibility 권한이 필요합니다. 설정 열기.',
    pasteDiagnostics: {
      label: '⚠ 자동 붙여넣기 실패',
      toolFallback: '붙여넣기 도구',
      notice: {
        copiedNotPasted: '복사했지만 붙여넣지 못했습니다',
        nothingPasted: '붙여넣은 내용이 없습니다',
      },
      hint: {
        accessibilityMissing:
          '자동 붙여넣기 실패: Accessibility 권한이 필요합니다. 복사됨 — 수동으로 붙여넣으세요.',
        toolMissing: ({ tool }) =>
          `자동 붙여넣기 실패: ${tool}이(가) 설치되어 있지 않습니다. 복사됨 — ${tool}을(를) 설치하거나 수동으로 붙여넣으세요.`,
        timeout:
          '자동 붙여넣기가 시간 초과되었습니다. 컴포지터가 바쁠 수 있습니다. 복사됨 — 수동으로 붙여넣거나 다시 시도하세요.',
        synthUnsupported:
          '이 플랫폼에서는 자동 붙여넣기를 사용할 수 없습니다. 복사됨 — 수동으로 붙여넣으세요.',
        previousAppLost:
          '자동 붙여넣기 건너뜀: 원본 앱으로 포커스를 되돌리지 못했습니다. 복사됨 — 수동으로 붙여넣으세요.',
        clipboardChanged:
          '자동 붙여넣기 취소: 복사 후 클립보드가 바뀌어 아무것도 붙여넣지 않았습니다. 다시 복사하세요.',
        unknown: '자동 붙여넣기 실패. 복사됨 — 수동으로 붙여넣으세요.',
      },
    },
    captureSkipped: {
      label: '⚠ 복사가 저장되지 않음',
      otp: '마지막 복사가 일회용 코드로 판단되어 저장되지 않았습니다.',
      secret: '마지막 복사가 기밀 정보로 분류되어 저장되지 않았습니다.',
    },
  },
  actionMenu: {
    title: '빠른 동작',
    close: '닫기',
    actions: {
      SummarizeFirstSentence: '요약(첫 문장)',
      FormatJson: 'JSON 정리',
      ExtractTasks: '작업 추출',
      RedactSecrets: '비밀 정보 마스킹',
    },
    aiActions: {
      Summarize: '요약',
      Rewrite: '다시 쓰기',
      FormatMarkdown: 'Markdown 형식화',
      ExtractTasks: '작업 정리',
      ExplainCode: '코드 설명',
    },
    aiBadge: 'AI',
    aiCancel: '취소',
    aiUnavailable: '지금은 AI 작업을 사용할 수 없습니다.',
    aiChecking: 'AI 작업을 사용할 수 있는지 확인하는 중…',
    aiDisabled: 'AI 작업이 설정에서 꺼져 있습니다.',
    aiPreparing: '기기 내 모델을 준비하는 중입니다. 잠시 후 다시 시도하세요.',
    aiLanguageUnsupported: 'AI 작업이 아직 이 언어를 지원하지 않습니다.',
    notApplicable: {
      image: '이미지에는 적용할 수 없습니다.',
      fileList: '파일에는 적용할 수 없습니다.',
      url: '이 작업은 URL에 적용할 수 없습니다.',
    },
    aiRemediation: {
      'ai.unavailable.apple_intelligence_not_enabled':
        'AI 동작을 사용하려면 시스템 설정에서 Apple Intelligence를 켜세요.',
      'ai.unavailable.device_not_eligible':
        '이 Mac은 Apple Intelligence를 지원하지 않습니다(Apple 실리콘 필요).',
      'ai.unavailable.model_not_ready':
        '온디바이스 모델을 다운로드 중입니다. 잠시 후 다시 시도하세요.',
      'ai.unavailable.asset_missing': '필요한 온디바이스 자산을 사용할 수 없습니다.',
      'ai.unavailable.rate_limited': '온디바이스 모델이 사용 중입니다. 잠시 후 다시 시도하세요.',
    },
    tauriRequired: '빠른 동작에는 Tauri 런타임이 필요합니다.',
    generating: '생성 중…',
    working: '처리 중…',
    done: '완료',
    resultTitle: '결과',
    copyResult: '복사',
    copyFailed: '결과를 복사하지 못했습니다.',
    saveFailed: '결과를 저장하지 못했습니다.',
    copied: '복사됨',
    saveResult: '새 항목으로 저장',
    saved: '저장됨',
    previousResult: '이전 결과',
    pasteResult: '붙여넣기',
    pasteFailed: '결과를 붙여넣지 못했습니다.',
    nameEntry: '이름 지정…',
    editText: '텍스트 편집',
    extractText: '텍스트 추출',
    notReadable: '마스킹된 이미지는 읽지 않습니다.',
    noTextFound: '이 이미지에서 텍스트를 찾지 못했습니다.',
    imageOnly: '텍스트는 이미지에서만 추출할 수 있습니다.',
    notEditable: '마스킹된 항목은 편집할 수 없습니다.',
    editResult: '편집',
    editorLabel: '편집 가능한 결과 텍스트',
    updateEntry: '항목 업데이트',
    updated: '업데이트됨',
    updateFailed: '항목을 업데이트하지 못했습니다:',
    fillTemplate: '필드 채우기…',
    fillForm: {
      title: '필드 채우기',
      hint: '각 {{필드}}는 한 번만 입력하면 나오는 모든 곳에 채워집니다. 고정 항목은 바뀌지 않고 채운 텍스트는 저장되지 않습니다.',
      fill: '채우기',
      cancel: '취소',
      noFields: '이 고정 항목에는 채울 {{필드}}가 없습니다.',
      tooLarge: '채운 텍스트가 항목 크기 제한을 넘습니다.',
      tooManyFields: (n) => `이 고정 항목에는 채울 필드가 ${n}종류보다 많습니다.`,
    },
    nameForm: {
      title: '이 항목에 이름 지정',
      name: '이름',
      aliases: '다른 검색어',
      aliasesHint: '여러 개는 쉼표로 구분합니다.',
      save: '이름 저장',
      remove: '이름 삭제',
      cancel: '취소',
      pinNote: '이름을 지정하면 항목이 고정됩니다.',
    },
  },
  pastePicker: {
    title: '붙여넣기 형식',
    keepOriginal: '원래 형식 유지',
    categories: {
      files: '파일',
      image: '이미지',
      plainText: '일반 텍스트',
      html: '서식 있는 텍스트 (HTML)',
      richText: '서식 있는 텍스트 (RTF)',
    },
    descriptions: {
      original: '복사할 때의 모든 형식. 붙여넣을 앱이 지원하는 형식을 고릅니다.',
      files: '파일 자체. 파일 관리자에서 끌어온 것과 같습니다.',
      image: '이미지로. 이미지 편집기, 채팅, 문서용입니다.',
      plainText: '글자만. 글꼴, 링크, 레이아웃은 빠집니다.',
      html: '웹 서식을 받는 앱에서 링크, 굵게, 목록을 유지합니다.',
      richText: '워드 프로세서용으로 글꼴과 스타일을 유지합니다.',
    },
  },
  contextMenu: {
    label: '항목 동작',
    paste: '붙여넣기',
    copy: '복사',
    pasteAs: '형식 선택하여 붙여넣기…',
    copyAndReturn: '복사 후 돌아가기',
    copyAs: '형식을 선택하여 복사…',
    pin: '고정',
    unpin: '고정 해제',
    actions: '동작…',
    delete: '삭제',
  },
  setup: {
    title: 'Nagori 설정',
    intro:
      'Nagori가 다른 앱에 붙여넣기 위해 필요한 권한을 허용하세요. 시스템 설정에서 나중에 변경할 수 있습니다. 허용하지 않아도 기록을 검색하고 항목을 복사해 직접 붙여넣을 수 있습니다.',
    accessibility: {
      title: '접근성',
      required: '자동 붙여넣기에 필요',
      description:
        '접근성을 허용하면 Nagori가 기록을 포커스된 앱에 직접 붙여넣을 수 있습니다. “접근성 허용…”을 눌러 macOS 대화상자를 열고 Nagori 스위치를 켜세요.',
      descriptionLinux:
        'Wayland 세션에서 `wtype` 패키지를 설치하면 Nagori가 포커스된 앱에 Ctrl+V를 합성할 수 있습니다.',
      descriptionWindows:
        'Windows에서는 접근성에 해당하는 권한 없이도 Nagori가 포커스된 앱에 붙여넣을 수 있습니다. 여기서 설정할 항목은 없습니다.',
      screenshotAlt:
        '시스템 설정 → 개인 정보 보호 및 보안 → 접근성에서 Nagori 토글을 강조 표시한 스크린샷.',
      grantButton: '접근성 허용…',
      grantButtonRetry: '시스템 설정 열기',
      recheckButton: '다시 확인',
      requesting: '요청 중…',
      states: {
        NotRequested: '요청 안 됨',
        PromptShownNotGranted: '조치 필요',
        Granted: '허용됨',
        RevokedAfterGranted: '다시 활성화',
        Unavailable: '해당 없음',
      },
      statusLabel: '상태',
      messages: {
        NotRequested:
          'Nagori는 아직 macOS에 접근성을 요청하지 않았습니다. 아래 버튼을 누르면 시스템 대화상자가 표시됩니다.',
        PromptShownNotGranted:
          'macOS는 대화상자를 두 번 표시하지 않습니다. 시스템 설정을 열고 접근성 목록에서 Nagori를 켜세요.',
        Granted: '자동 붙여넣기를 사용할 수 있습니다.',
        RevokedAfterGranted:
          'Nagori는 이전에 접근성 권한을 받았습니다. 시스템 설정에서 다시 활성화하면 자동 붙여넣기를 복원할 수 있습니다.',
        UnavailableMacosFallback: '이 빌드에서는 접근성 상태를 사용할 수 없습니다.',
        UnavailableWindows:
          'Windows에서는 자동 붙여넣기에 접근성에 해당하는 권한이 필요하지 않습니다.',
        UnavailableLinux:
          'Linux의 자동 붙여넣기는 `wtype` 도우미에 의존합니다. 패키지 관리자를 통해 설치하세요.',
      },
      timeoutError:
        '60초 이내에 권한 허용을 감지하지 못했습니다. 시스템 설정 → 개인 정보 보호 및 보안 → 접근성에서 Nagori 스위치를 확인한 뒤 “다시 확인”을 누르세요.',
      requestError: '접근성 요청을 시작할 수 없습니다. 자세한 내용은 Console.app을 확인하세요.',
    },
  },
  settings: {
    title: '설정',
    backToPalette: '팔레트로 돌아가기',
    loading: '불러오는 중…',
    statusSaving: '저장 중…',
    statusSaved: '저장됨',
    statusError: '저장 실패: {error}',
    tauriRequired: '설정 저장에는 Tauri 런타임이 필요합니다.',
    tabs: {
      setup: '설정 시작',
      general: '일반',
      privacy: '개인 정보',
      ai: 'AI',
      cli: 'CLI',
      advanced: '고급',
    },
    ai: {
      legend: 'AI',
      enabled: 'AI 동작 사용',
      enabledHelp:
        '요약 같은 모델 기반 동작은 Apple Intelligence를 통해 기기에서 실행됩니다. 기본값은 꺼짐입니다.',
      provider: '공급자',
      providerDisabled: '없음',
      providerApple: 'Apple(온디바이스)',
      allowStreaming: '생성되는 대로 결과 스트리밍',
      allowStreamingHelp:
        '모델이 작성하는 동안 부분 출력을 표시합니다. 끄면 최종 결과만 표시합니다.',
      semanticIndex: '시맨틱 검색 인덱스',
      semanticIndexHelp:
        '온디바이스 임베딩을 만들어 텍스트뿐 아니라 의미로도 검색할 수 있게 합니다. Apple의 온디바이스 임베딩 모델(macOS)을 사용하며 기본값은 꺼짐입니다.',
      semanticIndexAcPowerOnly: 'AC 전원 연결 시에만 인덱싱',
      semanticIndexAcPowerOnlyHelp:
        '배터리 사용 중에는 백그라운드 임베딩을 일시 중지하여 전력을 아낍니다. 끄면 배터리에서도 인덱싱합니다.',
      imageTextIndex: '이미지 속 텍스트 검색',
      imageTextIndexHelp:
        '이 기기에서 이미지 속 텍스트를 백그라운드로 인식해 스크린샷을 보이는 텍스트로 찾을 수 있게 합니다. 비밀로 보이는 텍스트는 가리고 해당 이미지는 마스킹합니다. 끄면 인식한 텍스트를 지웁니다.',
      semanticIndexRebuild: '인덱스 다시 만들기',
      semanticIndexStatus: '인덱스 상태',
      semanticIndexProgress: ({ percent, indexed, total, pending }) =>
        `${percent}% (${indexed.toLocaleString('ko')} / ${total.toLocaleString('ko')}, ${pending.toLocaleString('ko')}개 대기 중)`,
      semanticIndexStateReady: '최신 상태',
      semanticIndexStateIndexing: '인덱싱 중…',
      semanticIndexStatePaused: '일시 중지됨(배터리 사용 중)',
      semanticIndexStateUnavailable: '임베딩 모델을 사용할 수 없음',
      semanticIndexStateUnsupported: '이 기기에서 지원되지 않음',
      semanticIndexStateDisabled: '꺼짐',
      status: '사용 가능 여부',
      statusAvailable: '사용 가능',
      statusUnavailable: '사용 불가',
      statusDisabled: '꺼짐',
      statusChecking: '확인 중…',
      statusUnknown: '확인할 수 없음',
      statusNoProvider: 'AI 동작을 사용하려면 공급자를 선택하세요',
    },
    capture: {
      legend: '캡처',
      enabled: '클립보드 캡처 사용',
      autoPaste: 'Enter에서 자동 붙여넣기',
      pasteFormatDefault: '기본 붙여넣기 형식',
      pasteFormatOptions: {
        preserve: '원본 형식',
        plain_text: '일반 텍스트',
      },
      hotkey: '전역 단축키',
      captureInitialClipboard: '시작 시 클립보드 캡처',
      captureInitialClipboardHelp:
        '활성화하면 시작 시점의 클립보드 내용을 기록에 추가합니다. 비활성화하면 기존 내용은 무시됩니다.',
    },
    retention: {
      legend: '보존',
      maxCount: '최대 항목 수',
      maxDays: '보존 기간(일)',
      maxDaysPlaceholder: '0 = 무제한',
      maxDaysHelp: '0으로 설정하면 항목을 무기한 보존합니다.',
      maxTotalBytes: '전체 저장 용량 제한',
      maxTotalBytesPlaceholder: '0 = 무제한',
      maxTotalBytesHelp: '고정된 항목은 이 제한에 포함되지 않으며 제한 때문에 삭제되지 않습니다.',
      maxBytes: '항목당 최대 바이트',
      maxImageBytes: '이미지당 최대 바이트',
      maxImageBytesHelp:
        '이미지는 텍스트 한도와 별도로 보관되어 큰 스크린샷도 기록됩니다. 값이 클수록 캡처 시 메모리를 더 사용합니다.',
      pasteDelayMs: '붙여넣기 지연(ms)',
    },
    privacy: {
      legend: '필터',
      appDenylistPasswordManagers: '비밀번호 관리자 차단',
      appDenylistPasswordManagersHelp:
        '번들 프리셋(1Password, Bitwarden, KeePassXC, Apple Passwords)에서의 복사를 정확한 앱 식별자로 차단합니다. 프리셋 내용은 고정되어 편집할 수 없습니다. 비밀번호 관리자에서 클립보드로 붙여넣을 일이 없다면 켜둔 채로 두는 것을 권장합니다.',
      appDenylistPresetLoading: '비밀번호 관리자 목록을 불러오는 중…',
      appDenylistPresetFailed:
        '비밀번호 관리자 목록을 불러오지 못해 아직 이 보호 기능을 켤 수 없습니다.',
      appDenylistPresetRetry: '다시 시도',
      appDenylistPatterns: '사용자 지정 패턴',
      appDenylistPatternsHelp:
        '한 줄에 부분 문자열 하나씩 입력합니다. 소스 앱 이름, 번들 ID, 실행 파일 경로 중 하나라도 포함되면 캡처되지 않습니다(대소문자 구분 없음). 프리셋에 없는 앱(Dashlane / LastPass / 사내 도구 등)을 차단하고 싶을 때 여기에 추가하세요.',
      appDenylistUnsupported:
        '현재 데스크톱 세션은 최상위 앱 정보를 제공하지 않으므로 앱별 차단이 동작하지 않습니다. 아래의 정규식 차단 목록이나 캡처 종류로 캡처 범위를 제한하세요.',
      regexDenylist: '정규식 차단 목록',
      regexDenylistHelp:
        '한 줄에 하나의 패턴(예: INTERNAL-\\d+). 일치하는 내용은 기록에 저장되지 않습니다. 각 패턴은 256바이트(UTF-8) 이하, 이스케이프하지 않은 ( ) 중첩은 최대 3단계까지 유지하세요. 복잡한 규칙은 그룹을 중첩하지 말고 여러 줄로 나눠 작성합니다.',
      secretHandling: '보안 정보 처리',
      secretHandlingHelp: 'API 키, JWT, 개인 키 등 비밀 정보로 분류된 항목을 저장할 때의 동작.',
      secretHandlingOptions: {
        block: '저장하지 않음(차단)',
        store_redacted: '마스킹된 상태로 저장(기본값)',
        store_full: '원문 그대로 저장(미리보기는 마스킹)',
      },
      blockSensitiveCaptures: '비공개·기밀 항목 저장 안 함',
      blockSensitiveCapturesHelp:
        '비밀번호나 API 키처럼 Private 또는 Secret으로 판정된 항목을 전혀 저장하지 않습니다. 마스킹된 사본을 남길 수 있는 위의 보안 정보 처리 모드보다 강력합니다.',
      otpDetection: '일회용 코드 감지',
      otpDetectionHelp:
        '6~8자리 숫자로만 이루어진 항목을 일회용 코드로 간주하여 다른 보안 정보와 마찬가지로 마스킹하거나 저장하지 않습니다.',
      captureKinds: '캡처 대상',
      captureKindsHelp: '꺼진 종류는 보안 정보 분류 전에 제외됩니다.',
      captureKindOptions: {
        text: '텍스트',
        url: 'URL',
        code: '코드',
        image: '이미지',
        fileList: '파일',
        richText: '서식 있는 텍스트',
        unknown: '알 수 없음',
      },
      storeFullWarning:
        "경고: '원문 그대로 저장'을 선택하면 API 키, JWT, 개인 키와 같은 비밀이 로컬 SQLite DB에 평문으로 남습니다. DB는 암호화되어 있지 않으므로 홈 디렉터리에 접근할 수 있는 모든 주체(백업, 동기화 클라이언트, 악성코드 등)가 비밀을 복원할 수 있습니다. 위험을 충분히 이해하지 못했다면 '마스킹된 상태로 저장'을 권장합니다.",
      storeFullConfirm:
        '비밀을 평문으로 저장하시겠습니까? DB는 암호화되지 않으며, 데이터 디렉터리 백업을 포함해 디스크에서 원문을 복원할 수 있습니다.',
      permanentDeleteOnDelete: '삭제한 항목을 즉시 디스크에서 지우기',
      permanentDeleteOnDeleteHelp:
        '활성화하면 항목을 삭제하는 즉시 디스크에서도 지웁니다. 비활성화하면 삭제한 항목이 목록에서는 바로 사라지지만, 디스크에서는 잠시 후 정기 정리 작업에서 지워집니다. Secret 항목은 설정과 관계없이 항상 즉시 지워집니다.',
      purgeDeletedNow: '삭제된 항목 지금 디스크에서 지우기',
      purgeDeletedRunning: '지우는 중…',
      purgeDeletedDone: '삭제된 항목 {count}개를 디스크에서 지웠습니다.',
      cloudSyncTitle: '데이터 폴더가 동기화 폴더 안에 있습니다',
      cloudSyncBody: (provider) =>
        `클립보드 기록이 암호화되지 않은 채 ${provider} 안에 저장되어 있어, 동기화 클라이언트가 전체 기록을 클라우드에 업로드할 수 있습니다. 데이터 폴더를 동기화 폴더 밖으로 옮기거나 동기화에서 제외하고, 디스크 전체 암호화를 켜는 것을 권장합니다.`,
      cloudSyncPath: '위치',
      regexDenylistAutosaveHint: '강조 표시된 정규식 오류를 수정하면 자동으로 저장됩니다.',
      regexErrors: {
        lineLabel: '{line}번째 줄:',
        tooLong:
          '너무 깁니다({bytes}바이트 > {limit}). 여러 줄로 나누거나 사용하지 않는 분기점을 제거하세요.',
        tooNested:
          '괄호 중첩 깊이 {depth}가 한계 {limit}를 초과합니다. 캡처하지 않는 그룹(?: … )을 한 번만 사용하거나 여러 줄로 나누세요.',
        invalidSyntax:
          '정규식 구문 오류: {error}. 리터럴 메타 문자를 \\\\로 이스케이프하거나 패턴을 수정하세요.',
        empty: '빈 항목입니다. 빈 줄을 제거하거나 패턴을 입력하세요.',
      },
    },
    cli: {
      legend: 'CLI',
      ipcEnabled: 'CLI에서 IPC 연결 허용',
      install: {
        legend: '명령줄 도구',
        help: '번들된 `nagori` 명령줄 도구를 ~/.local/bin에 설치하면 터미널에서 기록을 검색하고 붙여넣을 수 있습니다.',
        button: 'nagori CLI 설치',
        reinstall: '다시 설치',
        installing: '설치 중…',
        statusInstalled: 'nagori가 {path}에 연결되어 있습니다.',
        statusNotInstalled: 'nagori 명령줄 도구가 아직 설치되지 않았습니다.',
        installed: 'nagori를 {path}에 설치했습니다.',
        installedNeedsPath:
          'nagori를 {path}에 설치했습니다. 사용하려면 아래 디렉터리를 PATH에 추가하세요.',
        notOnPath:
          '{dir}가 아직 PATH에 없습니다. 다음 줄을 셸 프로필(예: ~/.zshrc)에 추가한 뒤 새 터미널을 여세요:',
        pathExport: 'export PATH="$HOME/.local/bin:$PATH"',
        unavailable: '번들된 CLI는 패키지된 앱에만 포함되며 개발 빌드에는 포함되지 않습니다.',
        unsupported:
          '이 플랫폼에서는 원클릭 설치를 사용할 수 없습니다. 번들된 nagori 실행 파일을 PATH에 있는 디렉터리로 복사하세요.',
      },
    },
    appearance: {
      legend: '표시',
      locale: '언어',
      theme: '테마',
      themeOptions: {
        system: '시스템',
        light: '라이트',
        dark: '다크',
      },
      recentOrder: '기록 정렬',
      recentOrderOptions: {
        by_recency: '최근순',
        by_use_count: '사용 횟수순',
        pinned_first_then_recency: '고정 항목 우선',
      },
    },
    integration: {
      legend: 'OS 통합',
      autoLaunch: '로그인 시 자동 실행',
      autoLaunchHelp:
        '운영체제 기본 기능(macOS: LaunchAgent / Windows: Run 레지스트리 / Linux: XDG 자동 시작)을 통해 로그인 시 Nagori를 실행합니다.',
      menuBar: '트레이 아이콘 표시',
      menuBarHelp:
        '시스템 트레이에 Nagori 아이콘을 표시합니다 (macOS: 메뉴 막대 / Windows: 알림 영역 / Linux: 상태 표시기). 백그라운드 전용으로 사용하려면 비활성화하세요.',
      menuBarRequired:
        '지금은 팔레트를 여는 전역 단축키가 없어 Nagori로 돌아오는 방법으로 트레이 아이콘이 계속 표시됩니다. 작동하는 단축키를 설정하면 숨길 수 있습니다.',
      clearOnQuit: '종료 시 고정되지 않은 기록 삭제',
      clearOnQuitHelp:
        '앱이 종료될 때 고정되지 않은 모든 항목을 제거합니다. 고정된 항목은 보존됩니다.',
      confirmClearHistory: '기록을 지우기 전에 확인',
      confirmClearHistoryHelp:
        '지우면 고정하지 않은 항목이 모두 삭제되며 되돌릴 수 없습니다. 끄면 확인 없이 지웁니다.',
    },
    display: {
      legend: '팔레트 표시',
      rowCount: '표시 행 수',
      rowCountHelp: '스크롤 전 팔레트에 표시할 최대 행 수(3–20).',
      previewPane: '미리보기 패널 표시',
      previewPaneHelp: '비활성화하면 결과 목록이 전체 너비를 차지해 팔레트가 컴팩트해집니다.',
    },
    hotkeys: {
      legend: '단축키',
      paletteHeading: '팔레트 단축키',
      paletteHelp:
        '팔레트 안에서 사용하는 단축키입니다. 변경하지 않은 항목은 기본 키를 사용합니다.',
      secondaryHeading: '보조 전역 단축키',
      secondaryHelp:
        '팔레트를 열지 않고도 동작하는 선택적 전역 단축키입니다. 필요한 항목만 설정하세요. 설정하지 않은 항목은 비활성화됩니다.',
      placeholder: '단축키 설정',
      recordingHint: '단축키를 누르세요…',
      recordingCancelHint: 'Esc로 취소',
      clearAriaLabel: '단축키 지우기',
      defaultMarker: '기본값',
      disabledMarker: '비활성화됨',
      notSet: '설정 안 됨',
      reset: '재설정',
      fieldAriaLabel: '{action} 단축키',
      restoreDefault: '{action} 기본값으로 되돌리기',
      removeShortcut: '{action} 단축키 해제',
      disableShortcut: '{action} 비활성화',
      paletteActions: {
        pin: '고정 전환',
        delete: '항목 삭제',
        'paste-as-plain': '형식 선택 붙여넣기',
        'copy-without-paste': '클립보드에 복사',
        clear: '검색 지우기',
        'open-preview': '확대 미리보기 전환',
      },
      secondaryActions: {
        'repaste-last': '최근 항목 다시 붙여넣기',
      },
    },
    updates: {
      legend: '업데이트',
      autoCheck: '자동으로 업데이트 확인',
      channel: '채널',
      checkNow: '지금 확인',
      checking: '확인 중…',
      upToDate: '최신 릴리스를 사용 중입니다.',
      available: '업데이트 사용 가능: {version}',
      availableManual:
        '업데이트 사용 가능: {version}. 현재 설치 형식에서는 자동 업데이트를 사용할 수 없습니다. GitHub에서 새 빌드를 다운로드하세요.',
      viewRelease: '릴리스 보기',
      downloadManual: 'GitHub에서 다운로드',
      installAndRestart: '설치 후 다시 시작',
      installHelp: '업데이트를 다운로드하고 서명을 확인한 뒤 Nagori를 교체하고 다시 시작합니다.',
      installHelpMacos:
        'macOS는 업데이트마다 새 앱으로 취급하므로, 자동 붙여넣기를 계속 쓰려면 Nagori의 손쉬운 사용 권한을 다시 켜야 할 수 있습니다.',
      downloading: '업데이트 다운로드 중…',
      downloadingProgress: '업데이트 다운로드 중… {percent}%',
      installingUpdate: '업데이트를 설치하는 중입니다. 곧 Nagori가 다시 시작됩니다.',
      installChanged: '제공되는 업데이트가 바뀌었습니다. 업데이트를 다시 확인하세요.',
      installInProgress: '이미 업데이트를 설치하는 중입니다.',
    },
    capabilities: {
      legend: '플랫폼 기능',
      help: 'Nagori가 현재 OS에서 사용할 수 있는 기능 목록입니다. "권한 필요"로 표시된 기능은 OS의 시스템 설정에서 액세스를 허용하면 사용할 수 있습니다.',
      platform: '플랫폼',
      tier: '계층',
      openSetup: '설정 열기',
      columns: { capability: '기능', status: '상태', detail: '세부 정보' },
      statuses: {
        available: '사용 가능',
        unsupported: '미지원',
        requiresPermission: '권한 필요',
        requiresExternalTool: '외부 도구',
        experimental: '실험적',
      },
      rows: {
        captureText: '텍스트 캡처',
        captureImage: '이미지 캡처',
        captureFiles: '파일 캡처',
        writeText: '텍스트 쓰기',
        writeImage: '이미지 쓰기',
        clipboardMultiRepresentationWrite: '다중 표현 쓰기',
        autoPaste: '자동 붙여넣기',
        globalHotkey: '전역 단축키',
        frontmostApp: '최전면 앱 감지',
        permissionsUi: '권한 UI',
        updateCheck: '업데이트 확인',
        previewQuickLook: '미리보기 (Quick Look)',
      },
    },
  },
  keybindings: {
    selectNext: '다음 결과',
    selectPrev: '이전 결과',
    selectFirst: '처음으로',
    selectLast: '끝으로',
    confirm: '선택 항목 붙여넣기',
    openActions: '빠른 동작 열기',
    togglePin: '고정 / 해제',
    delete: '삭제',
    openSettings: '설정 열기',
    close: '닫기',
  },
  time: {
    justNow: '방금',
    minutesAgo: (n: number): string => `${n}분 전`,
    hoursAgo: (n: number): string => `${n}시간 전`,
    daysAgo: (n: number): string => `${n}일 전`,
  },
  errors: {
    unknown: '알 수 없는 오류가 발생했습니다.',
    storage: '저장소 오류가 발생했습니다.',
    search: '검색 오류가 발생했습니다.',
    platform: 'OS 연동에 실패했습니다.',
    permission: '권한이 부족합니다.',
    ai: '빠른 동작에서 오류가 발생했습니다.',
    policy: '정책에 의해 동작이 차단되었습니다.',
    notFound: '찾을 수 없습니다.',
    invalidInput: '입력이 올바르지 않습니다.',
    unsupported: '이 플랫폼에서는 지원되지 않습니다.',
    configuration: '구성 오류입니다. 빌드 결함이므로 이슈로 보고해 주세요.',
    internal: '문제가 발생했습니다. 다시 시도해 주세요.',
    forbidden: '이 항목에서는 사용할 수 없습니다.',
    paste: '자동 붙여넣기에 실패했습니다. 복사됨 — 수동으로 붙여넣으세요.',
  },
  locales: {
    system: '시스템 (OS 따름)',
    en: 'English',
    ja: '日本語',
    ko: '한국어',
    'zh-Hans': '简体中文',
    'zh-Hant': '繁體中文',
    de: 'Deutsch',
    fr: 'Français',
    es: 'Español',
  },
  toasts: {
    autoPasteFailedTitle: '자동 붙여넣기에 실패했습니다',
    autoPasteFailedFallback: '자동 붙여넣기에 실패했습니다.',
    hotkeyRegisterFailedTitle: '단축키를 사용할 수 없습니다',
    hotkeyRegisterFailedFallback: '설정된 글로벌 단축키 등록에 실패했습니다.',
    openSettings: '설정 열기',
    dismiss: '닫기',
    accessibilityGrantedTitle: 'Accessibility 권한이 허용되었습니다',
  },
};

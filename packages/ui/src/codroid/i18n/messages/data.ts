// 渲染层数据映射与操作提示文案（会话标题、状态标签、notice 等）。

export const dataZh = {
  // 数据映射里的通用展示名。
  'data.you': '我',
  'data.untitledSession': '未命名会话',
  'data.defaultModel': '默认模型',
  'data.sessionLabel': '会话',
  'data.execution': '执行',
  'data.listSeparator': '；',

  // 消息与工具输出。
  'data.toolOutput': '工具输出：{text}',
  'data.toolReturned': '工具已返回结果',
  'data.image': '[图片]',
  'data.imageWithCaption': '[图片] {caption}',
  'data.file': '[文件] {name}',

  // 侧栏机器人状态。
  'data.botStatusRunning': '执行中',
  'data.botStatusOnline': '在线',

  // 审批标题。
  'data.approvalRunCommand': '运行命令？',
  'data.approvalNetworkAccess': '允许网络访问？',
  'data.approvalFileChanges': '允许修改文件？',
  'data.approvalFileAccess': '允许访问文件？',
  'data.approvalGeneric': '允许此操作？',

  // 轨迹。
  'data.traceTitle': '{bot} 的一次执行',
  'data.traceModelDetail': '输入 {input} tokens，输出 {output} tokens',
  'data.traceApprovalRecorded': '审批决定已记录',

  // 供应商预设提示。
  'data.providerHintOpenAiChat': 'OpenAI 兼容 Chat Completions',
  'data.providerHintOpenAiResponses': 'OpenAI Responses 接口',
  'data.providerHintAnthropicMessages': 'Anthropic Messages 接口',

  // 系统文件管理器名称。
  'data.fileManagerMac': '访达',
  'data.fileManagerWindows': '资源管理器',

  // 操作提示与错误。
  'data.noModelsNotice': '还没有可用模型，请先在设置 → 模型中配置',
  'data.cannotSelectDirectory': '当前环境无法选择目录',
  'data.selectProjectDirectory': '选择项目目录',
  'data.noSubdirectories': '这个目录下没有子目录',
  'data.browseDirectories': '浏览目录',
  'data.botDeleted': '机器人已删除',
  'data.cannotSend': '暂时无法发送消息',
  'data.botCreated': '已创建 {name}',
  'data.connectionSwitched': '连接已切换',
  'data.switchedToMock': '已切换到演示数据',
  'data.switchedDataSource': '已切换数据源',
  'data.restoredAutoConnect': '已恢复自动连接',
  'data.restartRequested': '已请求重启',
  'data.eventStreamReconnected': '已重连事件流',
  'data.reconnected': '已重新连接',
  'data.executionFailed': '执行失败',
  'data.approvalWaiting': '等待审批：{tool}',
  'data.userPreview': '你：{text}',
  'data.errorWithCode': '{message}（{code}）',
  'data.createBotFailed': '创建失败',
  'data.modelDiscoveryEmpty': '上游没有返回模型',
  'data.apiKeyRequired': '先填写 API Key',
  'data.connectionNotReady': '连接尚未就绪',

  // 聊天与资料页。
  'data.generating': '正在生成',
  'data.thinking': '正在思考',
  'data.emptyChatWithBot': '和 {name} 说点什么',
  'data.emptyContinueSession': '继续这段会话',
  'data.emptySelectSession': '选择一个会话',
  'data.emptyChatWithBotHint': '直接输入消息即可开始对话。',
  'data.emptyContinueSessionHint': '直接输入消息即可继续。',
  'data.emptySelectSessionHint': '从左侧选择机器人，或打开一个已有会话。',
  'data.executionEmptyTitle': '会话还没有消息',
  'data.executionEmptyDescription': '这个执行会话尚未产生消息。',
  'data.sessionDetail': '会话资料',
  'data.detailTabInfo': '资料',
  'data.detailTabTasks': '任务',
  'data.detailTabActivity': '活动',
  'data.sessionDetailLoadingTitle': '正在读取会话资料',
  'data.sessionDetailLoadingDescription': '归属、模型、工作区与工具权限。',
  'data.botDetailLoadingTitle': '正在读取机器人资料',
  'data.botDetailLoadingDescription': '配置与记忆索引。',
  'data.newBotTitle': '新建机器人',
  'data.newBotSubtitle': '头像、模型引用与工具级',

  // 新会话草稿。
  'data.newSession': '新会话',
  'data.freeSessions': '自由会话',
  'data.newSessionSuggestionProject1': '先梳理这个项目的结构',
  'data.newSessionSuggestionProject2': '看看最近的改动',
  'data.newSessionSuggestionProject3': '找一件可以上手的小事',
  'data.newSessionSuggestionFree1': '随便聊聊',
  'data.newSessionSuggestionFree2': '帮我梳理一个想法',
  'data.newSessionSuggestionFree3': '写一段示例代码',

  // 工作区空态。
  'data.preparingWorkspace': '正在准备工作区',
  'data.preparingWorkspaceHint': '通常只需要片刻。',
  'data.loadingWorkspaceHint': '正在读取机器人与项目。',
  'data.workspaceUnavailable': '工作区暂时不可用',
  'data.workspaceUnavailableHint': '如果持续如此，可以在调试中检查连接。',
  'data.openSettings': '打开设置',
  'data.noModelsTitle': '还没有可用模型',
  'data.noModelsDescription':
    '先在设置里添加模型供应商并启用至少一个模型，之后才能使用会话和项目。',
  'data.configureModels': '去配置模型',
  'data.selectProjectOrSession': '选择一个项目或会话',
  'data.selectProjectOrSessionHint':
    '点项目行尾的齿轮进入项目主页，或展开项目点开一段会话。',
  'data.selectBot': '选择一位机器人',
  'data.selectBotHint': '从左侧选择机器人开始对话。',
} as const

export const dataEn: Record<keyof typeof dataZh, string> = {
  'data.you': 'You',
  'data.untitledSession': 'Untitled session',
  'data.defaultModel': 'Default model',
  'data.sessionLabel': 'Session',
  'data.execution': 'Execution',
  'data.listSeparator': '; ',

  'data.toolOutput': 'Tool output: {text}',
  'data.toolReturned': 'The tool returned a result',
  'data.image': '[Image]',
  'data.imageWithCaption': '[Image] {caption}',
  'data.file': '[File] {name}',

  'data.botStatusRunning': 'Running',
  'data.botStatusOnline': 'Online',

  'data.approvalRunCommand': 'Run command?',
  'data.approvalNetworkAccess': 'Allow network access?',
  'data.approvalFileChanges': 'Allow file changes?',
  'data.approvalFileAccess': 'Allow file access?',
  'data.approvalGeneric': 'Allow this action?',

  'data.traceTitle': 'A run by {bot}',
  'data.traceModelDetail': 'Input {input} tokens, output {output} tokens',
  'data.traceApprovalRecorded': 'Approval decision recorded',

  'data.providerHintOpenAiChat': 'OpenAI-compatible Chat Completions',
  'data.providerHintOpenAiResponses': 'OpenAI Responses API',
  'data.providerHintAnthropicMessages': 'Anthropic Messages API',

  'data.fileManagerMac': 'Finder',
  'data.fileManagerWindows': 'File Explorer',

  'data.noModelsNotice':
    'No models available. Configure one in Settings → Models first.',
  'data.cannotSelectDirectory':
    'Folder selection is not available in this environment',
  'data.selectProjectDirectory': 'Select project folder',
  'data.noSubdirectories': 'No subdirectories here',
  'data.browseDirectories': 'Browse folders',
  'data.botDeleted': 'Bot deleted',
  'data.cannotSend': 'Unable to send messages right now',
  'data.botCreated': 'Created {name}',
  'data.connectionSwitched': 'Connection switched',
  'data.switchedToMock': 'Switched to demo data',
  'data.switchedDataSource': 'Data source switched',
  'data.restoredAutoConnect': 'Restored automatic connection',
  'data.restartRequested': 'Restart requested',
  'data.eventStreamReconnected': 'Event stream reconnected',
  'data.reconnected': 'Reconnected',
  'data.executionFailed': 'Execution failed',
  'data.approvalWaiting': 'Waiting for approval: {tool}',
  'data.userPreview': 'You: {text}',
  'data.errorWithCode': '{message} ({code})',
  'data.createBotFailed': 'Failed to create the bot',
  'data.modelDiscoveryEmpty': 'The upstream returned no models',
  'data.apiKeyRequired': 'Enter the API key first',
  'data.connectionNotReady': 'Connection is not ready',

  'data.generating': 'Generating',
  'data.thinking': 'Thinking',
  'data.emptyChatWithBot': 'Say something to {name}',
  'data.emptyContinueSession': 'Continue this session',
  'data.emptySelectSession': 'Select a session',
  'data.emptyChatWithBotHint': 'Type a message to start the conversation.',
  'data.emptyContinueSessionHint': 'Type a message to continue.',
  'data.emptySelectSessionHint':
    'Pick a bot on the left or open an existing session.',
  'data.executionEmptyTitle': 'This session has no messages yet',
  'data.executionEmptyDescription':
    "This execution session hasn't produced any messages yet.",
  'data.sessionDetail': 'Session details',
  'data.detailTabInfo': 'Info',
  'data.detailTabTasks': 'Tasks',
  'data.detailTabActivity': 'Activity',
  'data.sessionDetailLoadingTitle': 'Loading session details',
  'data.sessionDetailLoadingDescription':
    'Ownership, model, workspace, and tool permissions.',
  'data.botDetailLoadingTitle': 'Loading bot details',
  'data.botDetailLoadingDescription': 'Configuration and memory index.',
  'data.newBotTitle': 'New bot',
  'data.newBotSubtitle': 'Avatar, model reference, and tool level',

  'data.newSession': 'New session',
  'data.freeSessions': 'Free sessions',
  'data.newSessionSuggestionProject1': 'Map out this project first',
  'data.newSessionSuggestionProject2': 'Review recent changes',
  'data.newSessionSuggestionProject3': 'Find a small task to start with',
  'data.newSessionSuggestionFree1': 'Just chat',
  'data.newSessionSuggestionFree2': 'Help me shape an idea',
  'data.newSessionSuggestionFree3': 'Write some sample code',

  'data.preparingWorkspace': 'Preparing workspace',
  'data.preparingWorkspaceHint': 'This usually takes a moment.',
  'data.loadingWorkspaceHint': 'Loading bots and projects.',
  'data.workspaceUnavailable': 'Workspace is temporarily unavailable',
  'data.workspaceUnavailableHint':
    'If this persists, check the connection in Debug.',
  'data.openSettings': 'Open settings',
  'data.noModelsTitle': 'No models available',
  'data.noModelsDescription':
    'Add a model provider in Settings and enable at least one model before using sessions and projects.',
  'data.configureModels': 'Configure models',
  'data.selectProjectOrSession': 'Select a project or session',
  'data.selectProjectOrSessionHint':
    'Click the gear at the end of a project row to open its home, or expand a project and open a session.',
  'data.selectBot': 'Select a bot',
  'data.selectBotHint': 'Pick a bot on the left to start chatting.',
}

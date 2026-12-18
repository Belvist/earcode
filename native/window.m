#import <AppKit/AppKit.h>
#import <WebKit/WebKit.h>

@interface EARAI : NSObject<NSApplicationDelegate,NSWindowDelegate,WKScriptMessageHandler,WKNavigationDelegate>
@property(strong) NSWindow *window;
@property(strong) WKWebView *web;
@property(strong) NSURL *url;
@property BOOL hasDrafts;
@property BOOL english;
@property BOOL workspaceLoaded;
@property(strong) WKNavigation *workspaceLoad;
@property(strong) NSStackView *loadNotice;
@end

@implementation EARAI
- (void)alignTrafficLights {
    dispatch_async(dispatch_get_main_queue(), ^{
        // Center the 12pt buttons in our 46pt web header row (the system
        // titlebar alone would center them ~9pt too high), at fixed
        // 20pt steps from the left edge.
        NSButton *closeButton = [self.window standardWindowButton:NSWindowCloseButton];
        CGFloat titlebarHeight = closeButton.superview.frame.size.height;
        CGFloat y = titlebarHeight - 29;
        if (y < 0) y = 0;
        for (int i = 0; i < 3; i++) {
            NSButton *button = [self.window standardWindowButton:(NSWindowButton)(NSWindowCloseButton + i)];
            if (button) [button setFrame:NSMakeRect(12 + i * 20, y, 12, 12)];
        }
    });
}
- (void)windowDidEnterFullScreen:(NSNotification *)notification { [self alignTrafficLights]; }
- (void)windowDidExitFullScreen:(NSNotification *)notification { [self alignTrafficLights]; }
- (void)windowDidBecomeKey:(NSNotification *)notification { [self alignTrafficLights]; }

- (void)applicationDidFinishLaunching:(NSNotification *)note {
    NSRect frame=NSMakeRect(0,0,1220,800);
    NSSize screen=NSScreen.mainScreen.visibleFrame.size;
    frame.size.width=MIN(screen.width-48,frame.size.width);
    frame.size.height=MIN(screen.height-48,frame.size.height);
    self.window=[[NSWindow alloc] initWithContentRect:frame
        styleMask:NSWindowStyleMaskTitled|NSWindowStyleMaskClosable|NSWindowStyleMaskMiniaturizable|NSWindowStyleMaskResizable|NSWindowStyleMaskFullSizeContentView
        backing:NSBackingStoreBuffered defer:NO];
    self.window.titlebarAppearsTransparent=YES;
    self.window.titleVisibility=NSWindowTitleHidden;
    [self alignTrafficLights];
    self.window.title=@"EarCode";
    self.window.minSize=NSMakeSize(790,530);
    self.window.releasedWhenClosed=NO;
    self.window.delegate=self;
    [self.window center];
    [self.window setFrameAutosaveName:@"EARAIWindow"];
    WKWebViewConfiguration *config=[WKWebViewConfiguration new];
    [config.userContentController addScriptMessageHandler:self name:@"earai"];
    self.web=[[WKWebView alloc] initWithFrame:frame configuration:config];
    self.web.navigationDelegate=self;
    self.window.contentView=self.web;
    self.english = ![NSLocale.preferredLanguages.firstObject hasPrefix:@"ru"];
    [self retryWorkspace:nil];
    [self.window makeKeyAndOrderFront:nil];
    [NSApp activateIgnoringOtherApps:YES];
}
- (BOOL)applicationShouldTerminateAfterLastWindowClosed:(NSApplication *)sender {return NO;}
- (BOOL)applicationShouldHandleReopen:(NSApplication *)sender hasVisibleWindows:(BOOL)visible {
    // This is a user-initiated Dock/Finder reopen. "Visible" can include
    // an obscured window; the user's intention is to see the workspace.
    NSWindow *window = self.window;
    if (!window) return YES; // Let AppKit finish the initial launch.
    if (sender.isHidden) [sender unhide:nil];
    if (window.isMiniaturized) [window deminiaturize:nil];
    [window makeKeyAndOrderFront:nil];
    // Never steal focus from a project-picker or confirmation sheet.
    [window.attachedSheet makeKeyAndOrderFront:nil];
    return NO; // The existing single workspace handled this reopen.
}
// A WK process can die without ever producing a JS/UI error. Render recovery
// natively, and never replay a chat message, grant, or tool call. Retry just GETs
// the original ephemeral loopback owner URL; never log or display that URL.
- (void)retryWorkspace:(id)sender {
    [self.loadNotice removeFromSuperview];
    self.loadNotice = nil;
    self.workspaceLoaded = NO;
    self.workspaceLoad = [self.web loadRequest:[NSURLRequest requestWithURL:self.url]];
}
- (void)showLoadNotice {
    if (self.loadNotice) return;
    NSTextField *title = [NSTextField labelWithString:self.english ? @"The workspace isn’t responding" : @"Рабочая область не отвечает"];
    title.font = [NSFont systemFontOfSize:16 weight:NSFontWeightSemibold];
    NSTextField *detail = [NSTextField labelWithString:self.english ? @"Reopen the workspace without resending your task." : @"Можно открыть рабочую область заново, не отправляя задачу повторно."];
    NSButton *retry = [NSButton buttonWithTitle:self.english ? @"Reload workspace" : @"Открыть заново" target:self action:@selector(retryWorkspace:)];
    NSStackView *notice = [NSStackView stackViewWithViews:@[title, detail, retry]];
    notice.orientation = NSUserInterfaceLayoutOrientationVertical;
    notice.alignment = NSLayoutAttributeCenterX;
    notice.spacing = 10;
    notice.edgeInsets = NSEdgeInsetsMake(18, 18, 18, 18);
    notice.translatesAutoresizingMaskIntoConstraints = NO;
    notice.wantsLayer = YES;
    notice.layer.backgroundColor = self.window.backgroundColor.CGColor;
    notice.layer.cornerRadius = 12;
    [self.web addSubview:notice];
    [NSLayoutConstraint activateConstraints:@[
        [notice.centerXAnchor constraintEqualToAnchor:self.web.centerXAnchor],
        [notice.centerYAnchor constraintEqualToAnchor:self.web.centerYAnchor]
    ]];
    self.loadNotice = notice;
}
- (void)webView:(WKWebView *)webView didFinishNavigation:(WKNavigation *)navigation {
    if (navigation != self.workspaceLoad) return;
    self.workspaceLoaded = YES;
    [self.loadNotice removeFromSuperview];
    self.loadNotice = nil;
}
- (void)workspaceLoadFailed:(WKNavigation *)navigation error:(NSError *)error {
    if (navigation != self.workspaceLoad || self.workspaceLoaded) return;
    if ([error.domain isEqualToString:NSURLErrorDomain] && error.code == NSURLErrorCancelled) return;
    [self showLoadNotice];
}
- (void)webView:(WKWebView *)webView didFailProvisionalNavigation:(WKNavigation *)navigation withError:(NSError *)error {
    [self workspaceLoadFailed:navigation error:error];
}
- (void)webView:(WKWebView *)webView didFailNavigation:(WKNavigation *)navigation withError:(NSError *)error {
    [self workspaceLoadFailed:navigation error:error];
}
- (void)webViewWebContentProcessDidTerminate:(WKWebView *)webView {
    self.workspaceLoaded = NO;
    [self showLoadNotice];
}
- (BOOL)confirmDiscard {
    if (!self.hasDrafts) return YES;
    NSAlert *alert=[NSAlert new];
    alert.messageText=self.english?@"Close EarCode without saving?":@"Закрыть EarCode без сохранения?";
    alert.informativeText=self.english?@"Unsaved edits and chat drafts will be lost.":@"Несохранённые правки и черновики чатов будут потеряны.";
    [alert addButtonWithTitle:self.english?@"Keep editing":@"Продолжить работу"];
    [[alert addButtonWithTitle:self.english?@"Discard changes":@"Закрыть без сохранения"] setHasDestructiveAction:YES];
    if ([alert runModal] != NSAlertSecondButtonReturn) return NO;
    self.hasDrafts=NO;
    return YES;
}
- (BOOL)windowShouldClose:(NSWindow *)sender {
    [sender orderOut:nil];
    return NO;
}
- (NSApplicationTerminateReply)applicationShouldTerminate:(NSApplication *)sender {
    return [self confirmDiscard] ? NSTerminateNow : NSTerminateCancel;
}
- (void)closeTab:(id)sender {
    [self.web evaluateJavaScript:@"window.earaiCloseTab?.()" completionHandler:nil];
}
- (void)webView:(WKWebView *)webView decidePolicyForNavigationAction:(WKNavigationAction *)action decisionHandler:(void(^)(WKNavigationActionPolicy))handler {
    NSURL *url=action.request.URL;
    BOOL local=[url.host isEqualToString:self.url.host] && [url.port isEqual:self.url.port] && [url.scheme isEqualToString:@"http"];
    handler(local?WKNavigationActionPolicyAllow:WKNavigationActionPolicyCancel);
}
- (void)userContentController:(WKUserContentController *)controller didReceiveScriptMessage:(WKScriptMessage *)message {
    if (!message.frameInfo.isMainFrame) return;
    if ([message.body isEqual:@"en"] || [message.body isEqual:@"ru"]) {
        self.english=[message.body isEqual:@"en"];
        NSArray *titles=self.english?
            @[@[@"Hide EarCode",@"Close Tab",@"Close Window",@"Quit EarCode"],@[@"Undo",@"Redo",@"Cut",@"Copy",@"Paste",@"Select All"]]:
            @[@[@"Скрыть EarCode",@"Закрыть вкладку",@"Закрыть окно",@"Завершить EarCode"],@[@"Отменить",@"Повторить",@"Вырезать",@"Копировать",@"Вставить",@"Выделить всё"]];
        for (NSInteger group=0;group<2;group++){
            NSMenuItem *item=[NSApp.mainMenu itemAtIndex:group];
            if (group==1) item.submenu.title=item.title=self.english?@"Edit":@"Правка";
            NSArray *labels=titles[group];
            for(NSInteger i=0;i<MIN((NSInteger)labels.count,item.submenu.numberOfItems);i++){
                [item.submenu itemAtIndex:i].title=labels[i];
            }
        }
    } else if ([message.body isEqual:@"openNvidiaModels"]) {
        // Only a fixed documentation URL; the web view cannot supply an external destination.
        WKSecurityOrigin *origin=message.frameInfo.securityOrigin;
        if ([origin.protocol isEqualToString:@"http"] && [origin.host isEqualToString:self.url.host]
            && origin.port==self.url.port.integerValue) {
            [[NSWorkspace sharedWorkspace] openURL:[NSURL URLWithString:@"https://docs.api.nvidia.com/nim/reference/llm-apis"]];
        }
    } else if ([message.body isEqual:@"folder"]) {
        NSOpenPanel *panel=[NSOpenPanel openPanel];
        panel.canChooseDirectories=YES;
        panel.canChooseFiles=NO;
        panel.prompt=self.english?@"Open Project":@"Открыть проект";
        [panel beginSheetModalForWindow:self.window completionHandler:^(NSModalResponse result){
            if(result==NSModalResponseOK){
                [self.web callAsyncJavaScript:@"window.earaiFolder(path)" arguments:@{@"path":panel.URL.path}
                       inFrame:nil inContentWorld:WKContentWorld.pageWorld completionHandler:nil];
            }
        }];
    } else if ([message.body isEqual:@"dirty"] || [message.body isEqual:@"clean"]) {
        self.hasDrafts=[message.body isEqual:@"dirty"];
        self.window.documentEdited=self.hasDrafts;
    } else if ([message.body isEqual:@"closeWindow"]) {
        [self.window performClose:nil];
    } else if ([message.body isEqual:@"dark"] || [message.body isEqual:@"light"]) {
        self.window.appearance=[NSAppearance appearanceNamed:[message.body isEqual:@"dark"] ? NSAppearanceNameDarkAqua:NSAppearanceNameAqua];
    } else if ([message.body isEqual:@"drag"] && NSApp.currentEvent.type==NSEventTypeLeftMouseDown) {
        [self.window performWindowDragWithEvent:NSApp.currentEvent];
    }
}
@end

void earai_window(const char *url){
    @autoreleasepool {
        NSApplication *app=NSApplication.sharedApplication;
        [app setActivationPolicy:NSApplicationActivationPolicyRegular];
        EARAI *delegate=[EARAI new];
        delegate.url=[NSURL URLWithString:[NSString stringWithUTF8String:url]];
        app.delegate=delegate;
        NSMenu *menu=[NSMenu new];
        NSMenu *file=[NSMenu new];
        NSMenuItem *item=[menu addItemWithTitle:@"EarCode" action:nil keyEquivalent:@""];
        item.submenu=file;
        [file addItemWithTitle:@"Скрыть EarCode" action:@selector(hide:) keyEquivalent:@"h"];
        [file addItemWithTitle:@"Закрыть вкладку" action:@selector(closeTab:) keyEquivalent:@"w"].target=delegate;
        [file addItemWithTitle:@"Закрыть окно" action:@selector(performClose:) keyEquivalent:@"W"];
        [file addItemWithTitle:@"Завершить EarCode" action:@selector(terminate:) keyEquivalent:@"q"];
        NSMenu *edit=[[NSMenu alloc] initWithTitle:@"Правка"];
        [menu addItemWithTitle:@"Правка" action:nil keyEquivalent:@""].submenu=edit;
        [edit addItemWithTitle:@"Отменить" action:@selector(undo:) keyEquivalent:@"z"];
        [edit addItemWithTitle:@"Повторить" action:@selector(redo:) keyEquivalent:@"Z"];
        [edit addItemWithTitle:@"Вырезать" action:@selector(cut:) keyEquivalent:@"x"];
        [edit addItemWithTitle:@"Копировать" action:@selector(copy:) keyEquivalent:@"c"];
        [edit addItemWithTitle:@"Вставить" action:@selector(paste:) keyEquivalent:@"v"];
        [edit addItemWithTitle:@"Выделить всё" action:@selector(selectAll:) keyEquivalent:@"a"];
        app.mainMenu=menu;
        [app run];
    }
}

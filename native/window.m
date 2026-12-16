#import <AppKit/AppKit.h>
#import <WebKit/WebKit.h>

@interface EARAI : NSObject<NSApplicationDelegate,NSWindowDelegate,WKScriptMessageHandler,WKNavigationDelegate>
@property(strong) NSWindow *window;
@property(strong) WKWebView *web;
@property(strong) NSURL *url;
@property BOOL hasDrafts;
@property BOOL english;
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
    [self.web loadRequest:[NSURLRequest requestWithURL:self.url]];
    [self.window makeKeyAndOrderFront:nil];
    [NSApp activateIgnoringOtherApps:YES];
}
- (BOOL)applicationShouldTerminateAfterLastWindowClosed:(NSApplication *)sender {return NO;}
- (BOOL)applicationShouldHandleReopen:(NSApplication *)sender hasVisibleWindows:(BOOL)visible {
    if (!visible) [self.window makeKeyAndOrderFront:nil];
    return YES;
}
- (BOOL)confirmDiscard {
    if (!self.hasDrafts) return YES;
    NSAlert *alert=[NSAlert new];
    alert.messageText=self.english?@"Close EarCode without saving?":@"Закрыть EarCode без сохранения?";
    alert.informativeText=self.english?@"You will lose the unsaved changes in your tabs.":@"Во вкладках есть несохранённые изменения. При выходе они будут потеряны.";
    [alert addButtonWithTitle:self.english?@"Back to code":@"Вернуться к коду"];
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

// Per-turn Accessibility handle. No screenshots, synthetic global input,
// pasteboard, AppleScript, or UI access outside the selected application.
#import <AppKit/AppKit.h>
#import <ApplicationServices/ApplicationServices.h>

@interface ECWindow : NSObject
@property(strong) NSRunningApplication *process;
@property(strong) id window;
@property(strong) NSArray *elements;
@property(strong) NSArray *labels;
@property(copy) NSString *name;
@property(copy) NSString *title;
@property(strong) NSDate *expires;
@end
@implementation ECWindow
@end

static id attr(id node, CFStringRef name) {
    CFTypeRef value = NULL;
    if (AXUIElementCopyAttributeValue((__bridge AXUIElementRef)node, name, &value) != kAXErrorSuccess) return nil;
    return CFBridgingRelease(value);
}
static NSString *label(id node, CFStringRef key) {
    id value = attr(node,key);
    if (![value isKindOfClass:NSString.class] || [value length] > 100) return @"";
    return value;
}
// Keep the exact AX object, including when another window becomes main.
static NSArray *windows(NSRunningApplication *app, NSString *name) {
    NSString *expected=[NSString stringWithFormat:@"/System/Applications/%@.app",name];
    if (!app || app.terminated || app.hidden || ![app.bundleURL.path isEqual:expected]) return nil;
    id root = CFBridgingRelease(AXUIElementCreateApplication(app.processIdentifier));
    AXUIElementSetMessagingTimeout((__bridge AXUIElementRef)root,0.4);
    id all=attr(root,kAXWindowsAttribute);
    return [all isKindOfClass:NSArray.class] ? all : nil;
}
static BOOL belongs(id node, NSRunningApplication *app) {
    pid_t pid=0;
    return node && AXUIElementGetPid((__bridge AXUIElementRef)node,&pid)==kAXErrorSuccess &&
        pid>0 && pid==app.processIdentifier;
}
static NSString *windowTitle(id win, NSRunningApplication *app) {
    if (!belongs(win,app) || ![attr(win,kAXSubroleAttribute) isEqual:@"AXStandardWindow"] ||
        ![attr(win,kAXMinimizedAttribute) isEqual:@NO] || [attr(win,kAXModalAttribute) boolValue] ||
        [attr(win,CFSTR("AXSheets")) count]) return nil;
    id title=attr(win,kAXTitleAttribute);
    return [title isKindOfClass:NSString.class] && [title length]<=512 ? title : nil;
}
static BOOL current(ECWindow *selection) {
    return selection && [windows(selection.process,selection.name) containsObject:selection.window] &&
        [selection.title isEqual:windowTitle(selection.window,selection.process)];
}
static BOOL caret(id node, CFRange *range) {
    id value = attr(node,kAXSelectedTextRangeAttribute);
    return value && CFGetTypeID((__bridge CFTypeRef)value)==AXValueGetTypeID() &&
        AXValueGetValue((__bridge AXValueRef)value,kAXValueCFRangeType,range) &&
        range->location>=0 && range->length==0;
}
static NSString *describe(id node,NSString *name) {
    NSString *role=label(node,kAXRoleAttribute);
    if ([name isEqual:@"Calculator"] && ([role isEqual:@"AXStaticText"] ||
            ([role isEqual:@"AXTextField"] && ![label(node,kAXSubroleAttribute) containsString:@"Secure"]))) {
        id raw=attr(node,kAXValueAttribute);
        NSString *number=[raw isKindOfClass:NSNumber.class] ? [raw stringValue] :
            ([raw isKindOfClass:NSString.class] ? raw : nil);
        if (!number.length || number.length>100) return nil;
        return [@"display " stringByAppendingString:number];
    }
    if (![attr(node,kAXEnabledAttribute) boolValue]) return nil;
    if ([role isEqual:@"AXTextArea"] && [name isEqual:@"TextEdit"] &&
        ![label(node,kAXSubroleAttribute) containsString:@"Secure"]) {
        CFRange r;
        if (caret(node,&r)) return [NSString stringWithFormat:@"insert at cursor %ld",(long)r.location];
    }
    if ([role isEqual:@"AXScrollBar"] && [attr(node,kAXOrientationAttribute) isEqual:@"AXVerticalOrientation"]) {
        id pos=attr(node,kAXValueAttribute);
        if ([pos isKindOfClass:NSNumber.class]) return [NSString stringWithFormat:@"scroll vertical at %@",pos];
    }
    if (![role isEqual:@"AXButton"] && ![role isEqual:@"AXCheckBox"] && ![role isEqual:@"AXRadioButton"]) return nil;
    if ([@[@"AXCloseButton",@"AXMinimizeButton",@"AXZoomButton",@"AXFullScreenButton"] containsObject:label(node,kAXSubroleAttribute)]) return nil;
    NSString *title=label(node,kAXTitleAttribute);
    if (!title.length) title=label(node,kAXDescriptionAttribute);
    if (!title.length) return nil;
    return [NSString stringWithFormat:@"press %@ %@",role,title];
}
static char *reply(id value) {
    NSData *data=[NSJSONSerialization dataWithJSONObject:value options:0 error:nil];
    return strdup([[[NSString alloc] initWithData:data encoding:NSUTF8StringEncoding] UTF8String] ?: "{}");
}
#define FAIL(msg) return reply(@{@"error":@msg})
bool ec_trusted(void) { return AXIsProcessTrusted(); }

// Only requested from an explicit owner action. The prompt is asynchronous.
// Never cache a denial or assume that showing Settings grants permission.
bool ec_request_trust(void) {
    @autoreleasepool {
        if (AXIsProcessTrusted()) return true;
        NSDictionary *options = @{(__bridge NSString *)kAXTrustedCheckOptionPrompt: @YES};
        return AXIsProcessTrustedWithOptions((__bridge CFDictionaryRef)options);
    }
}
void ec_free(void *state) { @autoreleasepool { if (state) CFRelease(state); } }
void ec_reply_free(char *s) { free(s); }

// Each output slot transfers one retain to Rust, even on JSON decode errors.
char *ec_windows(void **slots, int capacity) {
 @autoreleasepool {
    if (!AXIsProcessTrusted()) FAIL("Accessibility permission required.");
    NSDictionary *apps=@{@"Calculator":@"com.apple.calculator",@"TextEdit":@"com.apple.TextEdit",@"Preview":@"com.apple.Preview"};
    NSMutableArray *rows=[NSMutableArray array];
    NSDate *deadline=[NSDate dateWithTimeIntervalSinceNow:4];
    for (NSString *name in [apps.allKeys sortedArrayUsingSelector:@selector(compare:)]) {
        for (NSRunningApplication *app in [NSRunningApplication runningApplicationsWithBundleIdentifier:apps[name]]) {
            for (id win in windows(app,name)) {
                if (rows.count>=(NSUInteger)capacity || deadline.timeIntervalSinceNow<=0) FAIL("Window list incomplete. Close extra windows and try again.");
                NSString *title=windowTitle(win,app);
                if (!title) continue;
                ECWindow *selection=[ECWindow new];
                selection.process=app; selection.name=name; selection.window=win; selection.title=title;
                slots[rows.count]=(__bridge_retained void *)selection;
                [rows addObject:@{@"app":name,@"title":title}];
            }
        }
    }
    return reply(rows);
 }
}

char *ec_computer(void **slot,void *selected,int index,const char *action,const char *text) {
 @autoreleasepool {
    // A new inspection supersedes the previous snapshot even if it fails;
    // an attempted action consumes it even if trust or the target changed.
    // Session::execute has already retired the corresponding Rust target IDs.
    ECWindow *saved = CFBridgingRelease(*slot);
    *slot = NULL;
    if (!AXIsProcessTrusted()) FAIL("Allow Accessibility for EarCode in System Settings first.");
    ECWindow *selection=(__bridge ECWindow *)selected;
    if (!current(selection)) FAIL("Selected window closed, hidden, renamed or blocked. Select it again.");
    NSString *name=selection.name;
    NSRunningApplication *app=selection.process;
    id win=selection.window;
    if (index<0) {
        NSMutableArray *queue=[NSMutableArray arrayWithObject:win], *elements=[NSMutableArray array], *labels=[NSMutableArray array];
        NSDate *deadline=[NSDate dateWithTimeIntervalSinceNow:3];
        for (NSUInteger i=0;i<queue.count && elements.count<64 && deadline.timeIntervalSinceNow>0;i++) {
            id node=queue[i];
            if (i && (!belongs(node,app) || ![attr(node,kAXWindowAttribute) isEqual:win])) continue;
            NSString *desc=describe(node,name);
            if (desc) { [elements addObject:node]; [labels addObject:desc]; }
            if (queue.count>=256) continue;
            CFArrayRef children=NULL;
            if (AXUIElementCopyAttributeValues((__bridge AXUIElementRef)node,kAXChildrenAttribute,0,256-queue.count,&children)==kAXErrorSuccess && children)
                [queue addObjectsFromArray:CFBridgingRelease(children)];
        }
        if (!current(selection)) FAIL("Window changed during inspection.");
        ECWindow *fresh=[ECWindow new];
        fresh.title=selection.title;
        fresh.process=app; fresh.name=name; fresh.window=win; fresh.elements=elements; fresh.labels=labels;
        fresh.expires=[NSDate dateWithTimeIntervalSinceNow:120];
        *slot=(__bridge_retained void *)fresh;
        return reply(@{@"controls":labels,@"window":fresh.title});
    }
    if (!saved || ![saved.name isEqual:name] || saved.process.terminated ||
        saved.process.processIdentifier!=app.processIdentifier || saved.expires.timeIntervalSinceNow<=0 ||
        ![saved.title isEqual:selection.title] || ![saved.window isEqual:win] || (NSUInteger)index>=saved.elements.count) FAIL("Window changed or expired. Inspect again.");
    id node=saved.elements[index];
    if (!belongs(node,app)) FAIL("Target unavailable.");
    NSString *desc=describe(node,name);
    if (![attr(node,kAXWindowAttribute) isEqual:win] || ![desc isEqual:saved.labels[index]] ||
        !current(selection)) FAIL("Target changed. Inspect again.");
    AXError result;
    if (!text && [desc hasPrefix:@"scroll "] && (!strcmp(action,"up") || !strcmp(action,"down"))) {
        result=AXUIElementPerformAction((__bridge AXUIElementRef)node,!strcmp(action,"up") ? kAXDecrementAction : kAXIncrementAction);
    } else if (text && !strcmp(action,"insert") && [desc hasPrefix:@"insert "]) {
        CFRange r;
        if (!caret(node,&r) || ![desc isEqual:[NSString stringWithFormat:@"insert at cursor %ld",(long)r.location]]) FAIL("Selection changed. Inspect again.");
        NSString *s=[NSString stringWithUTF8String:text];
        result=AXUIElementSetAttributeValue((__bridge AXUIElementRef)node,kAXSelectedTextAttribute,(__bridge CFStringRef)s);
    } else if (!text && !strcmp(action,"press") && [desc hasPrefix:@"press "]) {
        result=AXUIElementPerformAction((__bridge AXUIElementRef)node,kAXPressAction);
    } else FAIL("Action not supported on this control.");
    if (result!=kAXErrorSuccess) FAIL("Action could not be confirmed. Inspect the app before retrying.");
    return reply(@{@"accepted":@YES});
 }
}

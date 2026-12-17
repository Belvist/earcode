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
static id windowFor(NSRunningApplication *app) {
    if (!app || app.terminated || app.hidden) return nil;
    id root = CFBridgingRelease(AXUIElementCreateApplication(app.processIdentifier));
    AXUIElementSetMessagingTimeout((__bridge AXUIElementRef)root,0.4);
    id window = attr(root,kAXMainWindowAttribute);
    if (!window || [attr(window,kAXMinimizedAttribute) boolValue] ||
        ![attr(window,kAXSubroleAttribute) isEqual:@"AXStandardWindow"] ||
        [attr(window,CFSTR("AXSheets")) count]) return nil;
    return window;
}
static BOOL caret(id node, CFRange *range) {
    id value = attr(node,kAXSelectedTextRangeAttribute);
    return value && CFGetTypeID((__bridge CFTypeRef)value)==AXValueGetTypeID() &&
        AXValueGetValue((__bridge AXValueRef)value,kAXValueCFRangeType,range) &&
        range->location>=0 && range->length==0;
}
static NSString *describe(id node,NSString *name) {
    NSString *role=label(node,kAXRoleAttribute);
    if ([role isEqual:@"AXStaticText"] && [name isEqual:@"Calculator"]) {
        NSString *number=label(node,kAXValueAttribute);
        return number.length ? [@"display " stringByAppendingString:number] : nil;
    }
    if (![attr(node,kAXEnabledAttribute) boolValue]) return nil;
    if ([role isEqual:@"AXTextArea"] && [name isEqual:@"TextEdit"] &&
        ![label(node,kAXSubroleAttribute) containsString:@"Secure"]) {
        CFRange r;
        if (caret(node,&r)) return [NSString stringWithFormat:@"insert at cursor %ld",(long)r.location];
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
bool ec_trusted(void) {return AXIsProcessTrusted();}
void ec_free(void *state) { @autoreleasepool { if (state) CFRelease(state); } }
void ec_reply_free(char *s) { free(s); }

char *ec_computer(void **slot,const char *appName,int index,const char *text) {
 @autoreleasepool {
    // A new inspection supersedes the previous snapshot even if it fails;
    // an attempted action consumes it even if trust or the target changed.
    // Session::execute has already retired the corresponding Rust target IDs.
    ECWindow *saved = CFBridgingRelease(*slot);
    *slot = NULL;
    if (!AXIsProcessTrusted()) FAIL("Allow Accessibility for EarCode in System Settings first.");
    NSString *name=[NSString stringWithUTF8String:appName];
    NSString *bundle=@{@"Calculator":@"com.apple.calculator",@"TextEdit":@"com.apple.TextEdit",@"Preview":@"com.apple.Preview"}[name];
    if (!bundle) FAIL("Unsupported application");
    NSRunningApplication *app=[NSRunningApplication runningApplicationsWithBundleIdentifier:bundle].firstObject;
    NSString *expected=[NSString stringWithFormat:@"/System/Applications/%@.app",name];
    if (!app || ![app.bundleURL.path isEqual:expected]) FAIL("Open the selected system app first.");
    id win=windowFor(app);
    if (!win) FAIL("Show a standard document window without a dialog first.");
    if (index<0) {
        NSMutableArray *queue=[NSMutableArray arrayWithObject:win], *elements=[NSMutableArray array], *labels=[NSMutableArray array];
        NSDate *deadline=[NSDate dateWithTimeIntervalSinceNow:3];
        for (NSUInteger i=0;i<queue.count && elements.count<64 && deadline.timeIntervalSinceNow>0;i++) {
            id node=queue[i];
            NSString *desc=describe(node,name);
            if (desc) { [elements addObject:node]; [labels addObject:desc]; }
            if (queue.count>=256) continue;
            CFArrayRef children=NULL;
            if (AXUIElementCopyAttributeValues((__bridge AXUIElementRef)node,kAXChildrenAttribute,0,256-queue.count,&children)==kAXErrorSuccess && children)
                [queue addObjectsFromArray:CFBridgingRelease(children)];
        }
        if (![win isEqual:windowFor(app)]) FAIL("Window changed during inspection.");
        ECWindow *fresh=[ECWindow new];
        fresh.title=label(win,kAXTitleAttribute);
        fresh.process=app; fresh.name=name; fresh.window=win; fresh.elements=elements; fresh.labels=labels;
        fresh.expires=[NSDate dateWithTimeIntervalSinceNow:120];
        *slot=(__bridge_retained void *)fresh;
        return reply(@{@"controls":labels,@"window":fresh.title});
    }
    if (!saved || ![saved.name isEqual:name] || saved.process.terminated ||
        saved.process.processIdentifier!=app.processIdentifier || saved.expires.timeIntervalSinceNow<=0 ||
        ![saved.title isEqual:label(win,kAXTitleAttribute)] || ![saved.window isEqual:win] || (NSUInteger)index>=saved.elements.count) FAIL("Window changed or expired. Inspect again.");
    id node=saved.elements[index];
    NSString *desc=describe(node,name);
    if (![attr(node,kAXWindowAttribute) isEqual:win] || ![desc isEqual:saved.labels[index]] ||
        ![win isEqual:windowFor(app)]) FAIL("Target changed. Inspect again.");
    AXError result;
    if (text && [desc hasPrefix:@"insert "]) {
        CFRange r;
        if (!caret(node,&r) || ![desc isEqual:[NSString stringWithFormat:@"insert at cursor %ld",(long)r.location]]) FAIL("Selection changed. Inspect again.");
        NSString *s=[NSString stringWithUTF8String:text];
        result=AXUIElementSetAttributeValue((__bridge AXUIElementRef)node,kAXSelectedTextAttribute,(__bridge CFStringRef)s);
    } else if (!text && [desc hasPrefix:@"press "]) {
        result=AXUIElementPerformAction((__bridge AXUIElementRef)node,kAXPressAction);
    } else FAIL("Action not supported on this control.");
    if (result!=kAXErrorSuccess) FAIL("Action could not be confirmed. Inspect the app before retrying.");
    return reply(@{@"accepted":@YES});
 }
}

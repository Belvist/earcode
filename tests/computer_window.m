// Feed two synthetic windows into the real native bridge. This executable has
// no connection to an AX server and never sends input to a running process.
#import <AppKit/AppKit.h>
#import <ApplicationServices/ApplicationServices.h>
#include <assert.h>

@interface TestProcess : NSObject
@end
@implementation TestProcess
- (BOOL)isTerminated { return NO; }
- (BOOL)isHidden { return NO; }
- (pid_t)processIdentifier { return 73; }
- (NSURL *)bundleURL { return [NSURL fileURLWithPath:@"/System/Applications/Calculator.app"]; }
@end

static NSObject *fakeRoot, *first, *second, *button, *display;
static NSArray *visible;
static NSString *caption, *digit;
static BOOL moved, modal, secure;
static int presses;
static id value(id node, NSString *attribute) {
    if (node==fakeRoot) return [attribute isEqual:@"AXWindows"] ? visible : nil;
    if (node==first || node==second)
        return @{@"AXTitle":caption,@"AXRole":@"AXWindow",@"AXSubrole":@"AXStandardWindow",
                 @"AXMinimized":@NO,@"AXModal":@(modal)}[attribute];
    if (node==button)
        return @{@"AXWindow":moved ? second : first,@"AXRole":@"AXButton",
                 @"AXTitle":digit,@"AXEnabled":@YES}[attribute];
    if (node==display)
        return @{@"AXWindow":first,@"AXRole":@"AXTextField",
                 @"AXSubrole":secure ? @"AXSecureTextField" : @"", @"AXValue":@(presses?7:0)}[attribute];
    return nil;
}
static AXError readValue(AXUIElementRef node,CFStringRef name,CFTypeRef *out) {
    *out=CFBridgingRetain(value((__bridge id)node,(__bridge NSString *)name));
    return *out ? kAXErrorSuccess : kAXErrorNoValue;
}
static AXError testChildren(AXUIElementRef node,CFStringRef name,CFIndex start,CFIndex limit,CFArrayRef *out) {
    if ((__bridge id)node!=first) return kAXErrorNoValue;
    *out=(CFArrayRef)CFBridgingRetain(@[button,display]);
    return kAXErrorSuccess;
}
static AXError perform(AXUIElementRef node, CFStringRef action) {
    assert((__bridge id)node==button && CFEqual(action,kAXPressAction));
    presses++;
    return kAXErrorSuccess;
}
#define AXIsProcessTrusted() true
#define AXUIElementCreateApplication(pid) ((AXUIElementRef)CFBridgingRetain(fakeRoot))
#define AXUIElementSetMessagingTimeout(node,t) ((void)0)
#define AXUIElementGetPid(node,pid) (*(pid)=73,kAXErrorSuccess)
#define AXUIElementCopyAttributeValue readValue
#define AXUIElementCopyAttributeValues testChildren
#define AXUIElementPerformAction perform
#define AXUIElementSetAttributeValue(node,key,val) ((void)(val),kAXErrorFailure)
#include "../native/computer.m"

static void *slot;
static ECWindow *selection;
static NSDictionary *call(int index) {
    char *result=ec_computer(&slot,(__bridge void *)selection,index,index<0?"inspect":"press",NULL);
    NSData *data=[NSData dataWithBytes:result length:strlen(result)];
    ec_reply_free(result);
    return [NSJSONSerialization JSONObjectWithData:data options:0 error:NULL];
}
int main(void) {
 @autoreleasepool {
    fakeRoot=[NSObject new]; first=[NSObject new]; second=[NSObject new];
    button=[NSObject new]; display=[NSObject new];
    caption=@"Calculator"; digit=@"7";
    visible=@[first];
    selection=[ECWindow new];
    selection.window=first; selection.title=caption; selection.name=@"Calculator";
    selection.process=(NSRunningApplication *)[TestProcess new];
    assert([call(-1)[@"controls"] containsObject:@"display 0"]);
    visible=@[second,first]; // A focus change must not redirect the press.
    assert([call(0)[@"accepted"] boolValue]);
    assert(call(0)[@"error"] && !slot);
    assert([call(-1)[@"controls"] containsObject:@"display 7"]);
    visible=@[second]; // Same title, different object.
    assert(call(0)[@"error"] && !slot);
    assert(call(-1)[@"error"] && !slot);
    visible=@[first];
    assert(call(-1)[@"controls"]);
    caption=@"Renamed";
    assert(call(0)[@"error"] && !slot);
    caption=selection.title;
    assert(call(-1)[@"controls"]);
    digit=@"8";
    assert(call(0)[@"error"] && !slot);
    digit=@"7";
    assert(call(-1)[@"controls"]);
    moved=YES;
    assert(call(0)[@"error"] && !slot);
    moved=NO; secure=YES;
    assert([call(-1)[@"controls"] count]==1);
    modal=YES;
    assert(call(0)[@"error"] && !slot);
    assert(presses==1);
    puts("PASS: focus switch, one press, readback, replay, replacement, rename, relabel, reparent, secure field, modal");
 }
 return 0;
}

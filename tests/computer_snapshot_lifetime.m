// Pure Foundation lifetime probe. The trust check is controlled by this
// translation unit, and the missing selection cannot reach running-app lookup.
// No AX permission prompt, enumeration, capture, or action is invoked.
#import <AppKit/AppKit.h>
#import <ApplicationServices/ApplicationServices.h>
#import <assert.h>
static bool testTrusted;
#define AXIsProcessTrusted() testTrusted
#include "../native/computer.m"
#undef AXIsProcessTrusted
static int released;
@interface ECLifetimeProbe : NSObject
@end
@implementation ECLifetimeProbe
- (void)dealloc { ++released; }
@end
int main(void) {
    for (int trust = 0; trust <= 1; ++trust) {
        for (int index = -1; index <= 0; ++index) {
            testTrusted = (bool)trust;
            int before = released;
            void *slot = (__bridge_retained void *)[ECLifetimeProbe new];
            @autoreleasepool {
                char *s = ec_computer(&slot, NULL, index, "inspect", NULL);
                assert(s);
                NSData *json = [NSData dataWithBytes:s length:strlen(s)];
                NSDictionary *error = [NSJSONSerialization JSONObjectWithData:json options:0 error:NULL];
                assert([error[@"error"] isEqualToString:(testTrusted ? @"Selected window closed, hidden, renamed or blocked. Select it again."
                                      : @"Allow Accessibility for EarCode in System Settings first.")]);
                ec_reply_free(s);
                if (slot != NULL) {
                    ec_free(slot); // Avoid leaking the fake object on a failing baseline.
                    fputs("FAIL: rejected native request left the old snapshot in its slot\n", stderr);
                    return 1;
                }
            }
            assert(released == before + 1);
        }
    }
    puts("PASS: failed inspection/action clears native slot and releases fake snapshot exactly once (4 cases)");
    return 0;
}

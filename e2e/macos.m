// Loaded by the tests into the GUI they start (`macos.mjs`), and into nothing else: yagura holds no
// part of it. It keeps the application off the screen and away from the user's clipboard, and does
// what the tests ask for through the descriptor they passed, which no other process has.
//
// A request is a line of JSON: `id`, `do`, and what that needs. The answer has the same `id`, and
// `value` or `error`.
#import <Cocoa/Cocoa.h>
#import <WebKit/WebKit.h>
#import <fcntl.h>
#import <objc/runtime.h>

static const int CHANNEL = 3;

// WebKit's own inspector, which answers what WebDriver would: Safari's driver operates Safari only.
@interface NSObject (Inspector)
- (void)connect;
- (WKWebView *)extensionHostWebView;
@end
@interface WKWebView (Private)
- (NSObject *)_inspector;
- (void)_simulateMouseMove:(NSEvent *)event;
- (pid_t)_webProcessIdentifier;
- (pid_t)_gpuProcessIdentifier;
- (pid_t)_networkProcessIdentifier;
@end

static NSPasteboard *clipboard;

static void replace(Class class, SEL selector, id block) {
  Method method = class_getInstanceMethod(class, selector);
  if (method == NULL) {
    fprintf(stderr, "e2e: no %s to replace\n", sel_getName(selector));
    _exit(1);
  }
  method_setImplementation(method, imp_implementationWithBlock(block));
}

/** Whether it is the application's window, of a class that is there only once it has one. */
static BOOL isMain(NSWindow *window) {
  return [window isKindOfClass:NSClassFromString(@"TaoWindow")];
}

static WKWebView *webViewIn(NSView *view) {
  if ([view isKindOfClass:WKWebView.class]) return (WKWebView *)view;
  for (NSView *part in view.subviews) {
    WKWebView *found = webViewIn(part);
    if (found) return found;
  }
  return nil;
}

/** Keeps every window invisible, and the user's own application in front. */
static void stayHidden(void) {
  void (^show)(NSWindow *, id) = ^(NSWindow *window, id sender) {
    window.alphaValue = 0;
    window.ignoresMouseEvents = YES;
    [window orderBack:nil];
  };
  replace(NSWindow.class, @selector(makeKeyAndOrderFront:), show);
  replace(NSWindow.class, @selector(orderFront:), show);
  replace(NSWindow.class, @selector(orderFrontRegardless), ^(NSWindow *window) {
    show(window, nil);
  });
  replace(NSApplication.class, @selector(activate), ^(id application) {});
  replace(NSApplication.class, @selector(activateIgnoringOtherApps:), ^(id application, BOOL ignoring) {});
  // Until it sets a policy it has no place in the Dock.
  replace(NSApplication.class, @selector(setActivationPolicy:), ^BOOL(id application, NSInteger policy) {
    return YES;
  });
  // It behaves as in front all the same; covered by others, the page would stop drawing.
  replace(NSWindow.class, @selector(occlusionState), ^NSWindowOcclusionState(NSWindow *window) {
    return NSWindowOcclusionStateVisible;
  });
  replace(NSWindow.class, @selector(isKeyWindow), ^BOOL(NSWindow *window) {
    return isMain(window);
  });
  replace(NSApplication.class, @selector(keyWindow), ^NSWindow *(NSApplication *application) {
    for (NSWindow *window in application.windows) {
      if (isMain(window)) return window;
    }
    return nil;
  });
  replace(NSApplication.class, @selector(isActive), ^BOOL(id application) {
    return YES;
  });
}

/** Gives the application a clipboard of its own. */
static void separateClipboard(void) {
  clipboard = [NSPasteboard pasteboardWithUniqueName];
  Class class = object_getClass(NSPasteboard.class);
  replace(class, @selector(generalPasteboard), ^(id board) {
    return clipboard;
  });
  // WebKit asks for it by name.
  SEL named = @selector(pasteboardWithName:);
  NSPasteboard *(*original)(id, SEL, NSString *) = (void *)class_getMethodImplementation(class, named);
  replace(class, named, ^(id board, NSString *name) {
    return [name isEqual:NSPasteboardNameGeneral] ? clipboard : original(board, named, name);
  });
}

/** Lets the keys reach a text field as they are, whichever input method the user has chosen. */
static void skipInputMethod(void) {
  replace(NSTextInputContext.class, NSSelectorFromString(@"handleEventByInputMethod:completionHandler:"),
          ^(id context, NSEvent *event, void (^done)(BOOL)) {
            done(NO);
          });
}

static WKWebView *page(void) {
  for (NSWindow *window in NSApp.windows) {
    WKWebView *found = isMain(window) ? webViewIn(window.contentView) : nil;
    if (found) return found;
  }
  return nil;
}

typedef void (^Answer)(id value, NSString *error);

static NSString *reason(NSError *error) {
  return error.userInfo[@"WKJavaScriptExceptionMessage"] ?: error.localizedDescription;
}

static void inInspector(NSString *script, NSDictionary *arguments, Answer answer) {
  WKWebView *inspector = page()._inspector.extensionHostWebView;
  if (inspector == nil) return answer(nil, @"the inspector is not there");
  [inspector callAsyncJavaScript:script
                       arguments:arguments
                         inFrame:nil
                  inContentWorld:WKContentWorld.pageWorld
               completionHandler:^(id value, NSError *error) {
                 answer(value, error ? reason(error) : nil);
               }];
}

/** Whether the page is loaded and the inspector ready for `call`; the first time, it opens that. */
static void openPage(Answer answer) {
  WKWebView *web = page();
  if (web == nil || web.URL == nil || web.loading) return answer(@NO, nil);
  if (web._inspector.extensionHostWebView == nil) {
    web.inspectable = YES;
    [web._inspector connect];
    return answer(@NO, nil);
  }
  inInspector(@"return globalThis.WI?.mainTarget?.DOMAgent !== undefined;", @{}, answer);
}

/** Has the inspector send a command of its protocol. */
static void call(NSDictionary *request, Answer answer) {
  inInspector(@"const command = WI.mainTarget[`${domain}Agent`][name];"
               "return JSON.stringify(await command.invoke(JSON.parse(params)));",
              @{@"domain" : request[@"domain"], @"name" : request[@"name"], @"params" : request[@"params"]}, answer);
}

/** The page as PNG, one pixel for each of its own. */
static void screenshot(Answer answer) {
  WKWebView *web = page();
  WKSnapshotConfiguration *configuration = [WKSnapshotConfiguration new];
  NSSize size = web.bounds.size;
  size.height -= web.safeAreaInsets.top;
  configuration.rect = NSMakeRect(0, 0, size.width, size.height);
  [web takeSnapshotWithConfiguration:configuration
                   completionHandler:^(NSImage *image, NSError *error) {
                     if (image == nil) return answer(nil, reason(error));
                     NSBitmapImageRep *pixels =
                         [[NSBitmapImageRep alloc] initWithBitmapDataPlanes:NULL
                                                                 pixelsWide:size.width
                                                                 pixelsHigh:size.height
                                                              bitsPerSample:8
                                                            samplesPerPixel:4
                                                                   hasAlpha:YES
                                                                   isPlanar:NO
                                                             colorSpaceName:NSCalibratedRGBColorSpace
                                                                bytesPerRow:0
                                                               bitsPerPixel:0];
                     pixels = [pixels bitmapImageRepByRetaggingWithColorSpace:NSColorSpace.sRGBColorSpace];
                     NSGraphicsContext *context = [NSGraphicsContext graphicsContextWithBitmapImageRep:pixels];
                     [NSGraphicsContext saveGraphicsState];
                     NSGraphicsContext.currentContext = context;
                     [image drawInRect:NSMakeRect(0, 0, size.width, size.height)];
                     [NSGraphicsContext restoreGraphicsState];
                     NSData *png = [pixels representationUsingType:NSBitmapImageFileTypePNG properties:@{}];
                     answer([png base64EncodedStringWithOptions:0], nil);
                   }];
}

/** Moves, presses or releases the mouse at a spot of the page. */
static void point(NSDictionary *request, Answer answer) {
  WKWebView *web = page();
  // The page starts below the title bar, the view behind it; both count from the top.
  NSPoint spot = NSMakePoint([request[@"x"] doubleValue], [request[@"y"] doubleValue] + web.safeAreaInsets.top);
  NSDictionary *types = @{
    @"move" : @(NSEventTypeMouseMoved),
    @"drag" : @(NSEventTypeLeftMouseDragged),
    @"down" : @(NSEventTypeLeftMouseDown),
    @"up" : @(NSEventTypeLeftMouseUp),
  };
  NSEventType type = [types[request[@"type"]] unsignedIntegerValue];
  NSEvent *event = [NSEvent mouseEventWithType:type
                                      location:[web convertPoint:spot toView:nil]
                                 modifierFlags:0
                                     timestamp:NSProcessInfo.processInfo.systemUptime
                                  windowNumber:web.window.windowNumber
                                       context:nil
                                   eventNumber:0
                                    clickCount:[request[@"clicks"] integerValue]
                                      pressure:type == NSEventTypeLeftMouseDown ? 1 : 0];
  // Straight to the view: its window takes presses for the gestures of a real mouse, and does not
  // pass on moves while the real pointer is elsewhere.
  if (type == NSEventTypeMouseMoved) [web _simulateMouseMove:event];
  else if (type == NSEventTypeLeftMouseDragged) [web mouseDragged:event];
  else if (type == NSEventTypeLeftMouseDown) [web mouseDown:event];
  else [web mouseUp:event];
  answer(nil, nil);
}

/** Presses or releases a key. */
static void key(NSDictionary *request, Answer answer) {
  WKWebView *web = page();
  NSDictionary *types = @{
    @"down" : @(NSEventTypeKeyDown),
    @"up" : @(NSEventTypeKeyUp),
    @"modifier" : @(NSEventTypeFlagsChanged),
  };
  NSEvent *event = [NSEvent keyEventWithType:[types[request[@"type"]] unsignedIntegerValue]
                                    location:NSZeroPoint
                               modifierFlags:[request[@"flags"] unsignedIntegerValue]
                                   timestamp:NSProcessInfo.processInfo.systemUptime
                                windowNumber:web.window.windowNumber
                                     context:nil
                                  characters:request[@"characters"]
                 charactersIgnoringModifiers:request[@"plain"]
                                   isARepeat:NO
                                     keyCode:[request[@"code"] unsignedShortValue]];
  // Straight to the view as well, but a shortcut may be the window's or a menu's.
  if (event.type == NSEventTypeKeyUp) [web keyUp:event];
  else if (event.type == NSEventTypeFlagsChanged) [web flagsChanged:event];
  else if (!(event.modifierFlags & NSEventModifierFlagCommand)) [web keyDown:event];
  else if (![web.window performKeyEquivalent:event]) [NSApp.mainMenu performKeyEquivalent:event];
  answer(nil, nil);
}

/** The ids of the processes that show the page. */
static void processes(Answer answer) {
  WKWebView *web = page();
  NSMutableArray *found = [NSMutableArray new];
  for (NSNumber *pid in @[ @(web._webProcessIdentifier), @(web._gpuProcessIdentifier), @(web._networkProcessIdentifier) ])
    if (pid.intValue != 0) [found addObject:pid];
  answer(found, nil);
}

static void perform(NSDictionary *request, Answer answer) {
  NSString *what = request[@"do"];
  if ([what isEqual:@"connect"]) return openPage(answer);
  if (page() == nil) return answer(nil, @"the window is gone");
  if ([what isEqual:@"call"]) return call(request, answer);
  if ([what isEqual:@"screenshot"]) return screenshot(answer);
  if ([what isEqual:@"point"]) return point(request, answer);
  if ([what isEqual:@"key"]) return key(request, answer);
  if ([what isEqual:@"processes"]) return processes(answer);
  if ([what isEqual:@"close"]) {
    answer(nil, nil);
    [clipboard releaseGlobally];
    // As its close button does.
    return [page().window performClose:nil];
  }
  answer(nil, [NSString stringWithFormat:@"macos.m has no %@", what]);
}

static void serve(void) {
  FILE *requests = fdopen(CHANNEL, "r");
  char *line = NULL;
  size_t size = 0;
  ssize_t length;
  while ((length = getline(&line, &size, requests)) > 0) {
    @autoreleasepool {
      NSData *data = [NSData dataWithBytes:line length:length];
      NSDictionary *request = [NSJSONSerialization JSONObjectWithData:data options:0 error:NULL];
      dispatch_async(dispatch_get_main_queue(), ^{
        perform(request, ^(id value, NSString *error) {
          NSDictionary *reply = error ? @{@"id" : request[@"id"], @"error" : error}
                                      : @{@"id" : request[@"id"], @"value" : value ?: NSNull.null};
          NSMutableData *text = [[NSJSONSerialization dataWithJSONObject:reply options:0 error:NULL] mutableCopy];
          [text appendBytes:"\n" length:1];
          const char *from = text.bytes;
          for (size_t left = text.length; left > 0;) {
            ssize_t written = write(CHANNEL, from, left);
            if (written < 0) _exit(1);
            from += written;
            left -= written;
          }
        });
      });
    }
  }
  // The tests are gone, and nobody can see that this is still here.
  _exit(1);
}

__attribute__((constructor)) static void start(void) {
  // What the application starts gets none of this.
  unsetenv("DYLD_INSERT_LIBRARIES");
  fcntl(CHANNEL, F_SETFD, FD_CLOEXEC);
  stayHidden();
  separateClipboard();
  skipInputMethod();
  [NSThread detachNewThreadWithBlock:^{
    serve();
  }];
}

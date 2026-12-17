"""Use the visible workspace controls in browser integration suites."""
def select_surface(page, surface):
    loc = page.locator
    if loc('#editorViewChoice').is_visible():
        loc('#editorViewChoice').click()
        loc(f'#popup [data-do=editorSurface][data-value="{surface}"]').click()
    else:
        loc(f'#surfaceMode [data-surface="{surface}"]').click()


def command(page, action, original):
    loc = page.locator
    if loc('#editorCommands').is_visible():
        loc('#editorCommands').click()
        loc(f'#popup [data-do="{action}"]').click()
    else:
        loc(original).click()


def chat_action(page, action, original):
    loc = page.locator
    if not loc(original).is_visible() and not loc('#editorChatMore').is_visible():
        loc('#panelButton').click()
    if loc('#editorChatMore').is_visible():
        loc('#editorChatMore').click()
        loc(f'#popup [data-do="{action}"]').click()
    else:
        loc(original).click()


def file_action(page, action):
    loc = page.locator
    buttons = loc(f'[data-do="{action}"]:visible')
    if not buttons.count() and loc('#editorFileMore').is_visible():
        loc('#editorFileMore').click()
    loc(f'[data-do="{action}"]:visible').first.click()

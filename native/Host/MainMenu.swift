// Standard Mac menu, without a nib file: About, Hide, Quit, Edit, View, Go, Window.
import AppKit

/// The commands the menu sends to the page (`window.__shelltownMenu`). The list is closed: the host never sends anything else.
enum PageCommand: String {
    case search, new, waiting, legend, dashboard, tour, terminals, sidebar

    var titleKey: String {
        switch self {
        case .search: return "menu.go.search"
        case .new: return "menu.go.new"
        case .waiting: return "menu.go.waiting"
        case .legend: return "menu.go.legend"
        case .dashboard: return "menu.go.dashboard"
        case .terminals: return "menu.go.terminals"
        case .sidebar: return "menu.go.sidebar"
        case .tour: return "menu.help.tour"
        }
    }
}

/// The menu bar. The Go menu's shortcuts are taken only while the page has the keys (`pageHasKeys`, `MenuKeys`): otherwise the key
/// equivalent is declined here, before any item is looked at, and AppKit hands the key on to whoever has it (a field of Settings, the
/// dock's browser page). Nothing is disabled: a click on the item in the menu bar always runs it.
final class MainMenuBar: NSMenu {
    var pageHasKeys: () -> Bool = { true }
    /// The action of the page's commands (`AppDelegate.pageCommand`): the items whose shortcuts are the page's.
    var commandAction: Selector?

    override func performKeyEquivalent(with event: NSEvent) -> Bool {
        if event.type == .keyDown, isPageCommandShortcut(event), !pageHasKeys() { return false }
        return super.performKeyEquivalent(with: event)
    }

    private func isPageCommandShortcut(_ event: NSEvent) -> Bool {
        guard let commandAction else { return false }
        let flags = event.modifierFlags.intersection(.deviceIndependentFlagsMask)
        return items.compactMap(\.submenu).flatMap(\.items).contains { item in
            item.action == commandAction
                && MenuKeys.isShortcut(itemKey: item.keyEquivalent, eventKey: event.charactersIgnoringModifiers, command: flags.contains(.command),
                                       controlOrOption: !flags.isDisjoint(with: [.control, .option]))
        }
    }
}

enum MainMenu {
    static func build(showMainWindowAction: Selector, showSettingsAction: Selector, commandAction: Selector, target: AnyObject,
                      pageHasKeys: @escaping () -> Bool) -> NSMenu {
        let main = MainMenuBar()
        main.pageHasKeys = pageHasKeys
        main.commandAction = commandAction
        let name = Product.name

        // Menu de l'application.
        let appMenu = NSMenu()
        appMenu.addItem(item(String(format: L("menu.about"), name), #selector(AppDelegate.showAbout(_:)), ""))
        appMenu.addItem(.separator())
        let settings = item(L("menu.settings"), showSettingsAction, ",")
        settings.target = target
        appMenu.addItem(settings)
        appMenu.addItem(.separator())
        let servicesMenu = NSMenu()
        let services = NSMenuItem(title: L("menu.services"), action: nil, keyEquivalent: "")
        services.submenu = servicesMenu
        appMenu.addItem(services)
        NSApp.servicesMenu = servicesMenu
        appMenu.addItem(.separator())
        appMenu.addItem(item(String(format: L("menu.hide"), name), #selector(NSApplication.hide(_:)), "h"))
        appMenu.addItem(item(L("menu.hideOthers"), #selector(NSApplication.hideOtherApplications(_:)), "h", [.command, .option]))
        appMenu.addItem(item(L("menu.showAll"), #selector(NSApplication.unhideAllApplications(_:)), ""))
        appMenu.addItem(.separator())
        appMenu.addItem(item(String(format: L("menu.quit"), name), #selector(NSApplication.terminate(_:)), "q"))
        add(appMenu, title: name, to: main)

        // Edit: everything goes through the responder chain to the web view.
        let edit = NSMenu(title: L("menu.edit"))
        edit.addItem(item(L("menu.undo"), Selector(("undo:")), "z"))
        edit.addItem(item(L("menu.redo"), Selector(("redo:")), "z", [.command, .shift]))
        edit.addItem(.separator())
        edit.addItem(item(L("menu.cut"), #selector(NSText.cut(_:)), "x"))
        edit.addItem(item(L("menu.copy"), #selector(NSText.copy(_:)), "c"))
        edit.addItem(item(L("menu.paste"), #selector(NSText.paste(_:)), "v"))
        edit.addItem(item(L("menu.selectAll"), #selector(NSText.selectAll(_:)), "a"))
        add(edit, title: L("menu.edit"), to: main)

        // View.
        let view = NSMenu(title: L("menu.view"))
        view.addItem(item(L("menu.fullscreen"), #selector(NSWindow.toggleFullScreen(_:)), "f", [.command, .control]))
        add(view, title: L("menu.view"), to: main)

        // Go: the page's keyboard shortcuts, repeated here so they can be found and a menu can trigger them. Each entry carries
        // a fixed command name (PageCommand); the page decides what to do with it.
        let go = NSMenu(title: L("menu.go"))
        func command(_ command: PageCommand, _ key: String, _ modifiers: NSEvent.ModifierFlags = [.command], in menu: NSMenu? = nil) {
            let entry = item(L(command.titleKey), commandAction, key, modifiers)
            entry.target = target
            entry.representedObject = command.rawValue
            (menu ?? go).addItem(entry)
        }
        command(.search, "k")
        command(.new, "n")
        command(.dashboard, "d")
        command(.terminals, "t")
        command(.sidebar, "b")
        go.addItem(.separator())
        command(.waiting, "j")
        go.addItem(.separator())
        command(.legend, "?")
        add(go, title: L("menu.go"), to: main)

        // Window. No File menu: Close lives here.
        let window = NSMenu(title: L("menu.window"))
        window.addItem(item(L("menu.minimize"), #selector(NSWindow.performMiniaturize(_:)), "m"))
        window.addItem(item(L("menu.zoom"), #selector(NSWindow.performZoom(_:)), ""))
        window.addItem(item(L("menu.close"), #selector(NSWindow.performClose(_:)), "w"))
        window.addItem(.separator())
        let show = item(String(format: L("menu.showWindow"), name), showMainWindowAction, "0")
        show.target = target
        window.addItem(show)
        window.addItem(.separator())
        window.addItem(item(L("menu.bringAll"), #selector(NSApplication.arrangeInFront(_:)), ""))
        add(window, title: L("menu.window"), to: main)
        NSApp.windowsMenu = window

        // Help: where to say that something goes wrong, the project's page, and the notices that come with the app.
        let help = NSMenu(title: L("menu.help"))
        help.addItem(item(L("menu.help.report"), #selector(AppDelegate.reportProblem(_:)), ""))
        help.addItem(item(String(format: L("menu.help.repository"), name), #selector(AppDelegate.openRepository(_:)), ""))
        // The demo's guided tour, again: the page starts the demo first if it does not run (never over real sessions).
        command(.tour, "", in: help)
        help.addItem(.separator())
        help.addItem(item(L("menu.help.acknowledgements"), #selector(AppDelegate.showAcknowledgements(_:)), ""))
        add(help, title: L("menu.help"), to: main)
        NSApp.helpMenu = help

        return main
    }

    private static func item(_ title: String, _ action: Selector, _ key: String, _ modifiers: NSEvent.ModifierFlags = [.command]) -> NSMenuItem {
        let menuItem = NSMenuItem(title: title, action: action, keyEquivalent: key)
        if !key.isEmpty { menuItem.keyEquivalentModifierMask = modifiers }
        return menuItem
    }

    private static func add(_ submenu: NSMenu, title: String, to main: NSMenu) {
        let holder = NSMenuItem(title: title, action: nil, keyEquivalent: "")
        holder.submenu = submenu
        main.addItem(holder)
    }
}

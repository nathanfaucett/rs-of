import AuthenticationServices
import UIKit

private struct Choice: Decodable {
    let username: String
    let selection: String
}

private struct Login: Decodable {
    let username: String
    let password: String
}

private func origin(_ service: ASCredentialServiceIdentifier) -> String? {
    let value = service.identifier
    switch service.type {
    case .domain:
        guard !value.isEmpty, value.utf8.allSatisfy({
            (48...57).contains($0) || (65...90).contains($0) ||
            (97...122).contains($0) || $0 == 45 || $0 == 46
        }) else { return nil }
        return "https://" + value.lowercased()
    case .URL:
        guard let url = URLComponents(string: value), url.scheme?.lowercased() == "https",
              url.user == nil, url.password == nil, let host = url.host, !host.isEmpty
        else { return nil }
        var result = "https://" + host.lowercased()
        if let port = url.port, port != 443 { result += ":\(port)" }
        return result
    @unknown default:
        return nil
    }
}

private func query(_ password: String, _ target: String, _ selection: String?) -> Data? {
    guard let folder = FileManager.default.containerURL(
        forSecurityApplicationGroupIdentifier: "group.com.aicacia.passwordmanager"
    ), !password.utf8.contains(0) else { return nil }
    let path = folder.appendingPathComponent("autofill.json").path
    let result: UnsafeMutablePointer<CChar>?
    if let selection = selection {
        result = provider_query(path, password, target, selection)
    } else {
        result = provider_query(path, password, target, nil)
    }
    guard let output = result else { return nil }
    defer { provider_free(output) }
    return Data(bytes: output, count: strlen(output))
}

final class Provider: ASCredentialProviderViewController {
    private let stack = UIStackView()
    private let field = UITextField()
    private var target = ""
    private var choices = [Choice]()
    private var finished = false

    override func prepareCredentialList(for serviceIdentifiers: [ASCredentialServiceIdentifier]) {
        guard serviceIdentifiers.count == 1, let verified = origin(serviceIdentifiers[0]) else {
            cancel()
            return
        }
        target = verified
        loadViewIfNeeded()
        let label = UILabel()
        label.numberOfLines = 0
        label.text = verified
        field.placeholder = "Master password"
        field.isSecureTextEntry = true
        field.borderStyle = .roundedRect
        stack.addArrangedSubview(label)
        stack.addArrangedSubview(field)
        button("Unlock", #selector(unlock))
    }

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = .systemBackground
        let scroll = UIScrollView()
        scroll.keyboardDismissMode = .onDrag
        stack.axis = .vertical
        stack.spacing = 12
        scroll.translatesAutoresizingMaskIntoConstraints = false
        stack.translatesAutoresizingMaskIntoConstraints = false
        view.addSubview(scroll)
        scroll.addSubview(stack)
        NSLayoutConstraint.activate([
            scroll.topAnchor.constraint(equalTo: view.safeAreaLayoutGuide.topAnchor),
            scroll.bottomAnchor.constraint(equalTo: view.safeAreaLayoutGuide.bottomAnchor),
            scroll.leadingAnchor.constraint(equalTo: view.layoutMarginsGuide.leadingAnchor),
            scroll.trailingAnchor.constraint(equalTo: view.layoutMarginsGuide.trailingAnchor),
            stack.widthAnchor.constraint(equalTo: scroll.frameLayoutGuide.widthAnchor),
            stack.topAnchor.constraint(equalTo: scroll.contentLayoutGuide.topAnchor),
            stack.bottomAnchor.constraint(equalTo: scroll.contentLayoutGuide.bottomAnchor),
            stack.leadingAnchor.constraint(equalTo: scroll.contentLayoutGuide.leadingAnchor),
            stack.trailingAnchor.constraint(equalTo: scroll.contentLayoutGuide.trailingAnchor)
        ])
        button("Cancel", #selector(cancel))
    }

    @discardableResult
    private func button(_ title: String, _ action: Selector) -> UIButton {
        let button = UIButton(type: .system)
        button.setTitle(title, for: .normal)
        button.addTarget(self, action: action, for: .touchUpInside)
        stack.addArrangedSubview(button)
        return button
    }

    @objc private func cancel() {
        finished = true
        field.text = nil
        extensionContext.cancelRequest(withError: NSError(
            domain: ASExtensionErrorDomain, code: ASExtensionError.Code.userCanceled.rawValue))
    }

    @objc private func unlock(_ sender: UIButton) {
        field.resignFirstResponder()
        field.isEnabled = false
        sender.isEnabled = false
        request(nil)
    }

    @objc private func selectLogin(_ sender: UIButton) {
        stack.arrangedSubviews.dropFirst().forEach {
            ($0 as? UIButton)?.isEnabled = false
        }
        request(choices[sender.tag].selection)
    }

    private func request(_ selection: String?) {
        guard let password = field.text, !password.isEmpty else { cancel(); return }
        let service = target
        DispatchQueue.global(qos: .userInitiated).async {
            let data = query(password, service, selection)
            DispatchQueue.main.async { [weak self] in
                guard let self = self, !self.finished else { return }
                guard let data = data else { self.cancel(); return }
                let decoder = JSONDecoder()
                if selection == nil {
                    guard let list = try? decoder.decode([Choice].self, from: data), !list.isEmpty
                    else { self.cancel(); return }
                    self.choices = list
                    self.field.isHidden = true
                    for (index, choice) in list.enumerated() {
                        self.button(choice.username, #selector(Provider.selectLogin)).tag = index
                    }
                } else {
                    guard let login = try? decoder.decode(Login.self, from: data)
                    else { self.cancel(); return }
                    self.finished = true
                    self.field.text = nil
                    self.extensionContext.completeRequest(
                        withSelectedCredential: ASPasswordCredential(user: login.username, password: login.password),
                        completionHandler: nil)
                }
            }
        }
    }
}

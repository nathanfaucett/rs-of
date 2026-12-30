require 'xcodeproj'

project = Xcodeproj::Project.open(Dir['*.xcodeproj'].fetch(0))
app = project.targets.find { |target| target.product_type == 'com.apple.product-type.application' } or abort 'Missing iOS app'
abort 'AutoFill already installed' if project.targets.any? { |target| target.name == 'AutoFill' }

provider = project.new_target(:app_extension, 'AutoFill', :ios, app.deployment_target)
group = project.main_group.new_group('AutoFill', '../../ios')
provider.add_file_references([group.new_file('Provider.swift')])
phase = provider.new_shell_script_build_phase('Build Rust AutoFill')
phase.shell_script = 'sh "$SRCROOT/../../ios/build.sh"'
phase.always_out_of_date = '1'
phase.output_paths = ['$(DERIVED_FILE_DIR)/libios_autofill.a']
provider.build_phases.unshift(provider.build_phases.delete(phase))

plist = Xcodeproj::Plist
[app, provider].each do |target|
  target.build_configurations.each do |config|
    settings = config.build_settings
    path = settings['CODE_SIGN_ENTITLEMENTS'] || "#{target.name}.entitlements"
    path = path.sub(%r{^\$\(SRCROOT\)/}, '')
    values = File.exist?(path) ? plist.read_from_path(path) : {}
    values['com.apple.developer.authentication-services.autofill-credential-provider'] = true
    values['com.apple.security.application-groups'] = ['group.com.aicacia.passwordmanager']
    plist.write_to_path(values, path)
    settings['CODE_SIGN_ENTITLEMENTS'] = path
    next if target == app

    host = app.build_configurations.find { |item| item.name == config.name }.build_settings
    settings.merge!(
      'PRODUCT_BUNDLE_IDENTIFIER' => 'com.aicacia.passwordmanager.AutoFill',
      'APPLICATION_EXTENSION_API_ONLY' => 'YES',
      'ENABLE_USER_SCRIPT_SANDBOXING' => 'NO',
      'SKIP_INSTALL' => 'YES',
      'SWIFT_VERSION' => '5.0',
      'INFOPLIST_FILE' => '../../ios/Info.plist',
      'SWIFT_OBJC_BRIDGING_HEADER' => '../../ios/Provider.h',
      'OTHER_LDFLAGS' => ['$(inherited)', '$(DERIVED_FILE_DIR)/libios_autofill.a', '-framework', 'Security']
    )
    %w[DEVELOPMENT_TEAM CODE_SIGN_STYLE TARGETED_DEVICE_FAMILY].each do |key|
      settings[key] = host[key] if host[key]
    end
  end
end
app.add_dependency(provider)
embed = app.new_copy_files_build_phase('Embed AutoFill')
embed.symbol_dst_subfolder_spec = :plug_ins
embed.add_file_reference(provider.product_reference).settings = { 'ATTRIBUTES' => ['RemoveHeadersOnCopy'] }
project.save

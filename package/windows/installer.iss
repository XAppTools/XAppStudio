[Setup]
AppId=XAppSigner
AppName=XAppStudio
AppVersion={#AppVersion}
AppVerName=XAppStudio {#AppVersion} ({#Arch})
PrivilegesRequired=lowest
DefaultDirName={localappdata}\Programs\XAppStudio
DisableDirPage=auto
ShowLanguageDialog=yes
UninstallDisplayIcon={app}\dist\xapp-gui.exe
SetupIconFile={#IconFile}
OutputDir={#Stage}
OutputBaseFilename=XApp-Signer-windows-{#Arch}-setup
#if Arch == "arm64"
ArchitecturesAllowed=arm64
#elif Arch == "x64"
ArchitecturesAllowed=x64compatible
#else
#error Unsupported architecture
#endif

[Languages]
Name: "italian"; MessagesFile: "compiler:Languages\Italian.isl"
Name: "english"; MessagesFile: "compiler:Default.isl"
Name: "spanish"; MessagesFile: "compiler:Languages\Spanish.isl"
Name: "french"; MessagesFile: "compiler:Languages\French.isl"
Name: "chinesesimplified"; MessagesFile: "ChineseSimplified.isl"
Name: "japanese"; MessagesFile: "compiler:Languages\Japanese.isl"

[CustomMessages]
italian.IosTools=Prepara i compilatori e importa l’SDK iOS da Xcode (diversi GB, possibile accesso Apple nel browser)
english.IosTools=Set up compilers and import the iOS SDK from Xcode (several GB, Apple sign-in may open in your browser)
spanish.IosTools=Configurar los compiladores e importar el SDK de iOS desde Xcode (varios GB, posible inicio de sesión de Apple)
french.IosTools=Configurer les compilateurs et importer le SDK iOS de Xcode (plusieurs Go, connexion Apple possible)
chinesesimplified.IosTools=安装编译器并从 Xcode 导入 iOS SDK（数 GB，可能需要在浏览器中登录 Apple）
japanese.IosTools=コンパイラを設定し Xcode から iOS SDK を読み込む（数 GB、ブラウザで Apple へのサインインが必要な場合があります）
italian.ToolsFailed=Preparazione incompleta. Riprova ora oppure esegui xapp-signer setup-ios in seguito.
english.ToolsFailed=Setup is incomplete. Retry now or run xapp-signer setup-ios later.
spanish.ToolsFailed=La preparación está incompleta. Reintenta ahora o ejecuta xapp-signer setup-ios después.
french.ToolsFailed=Configuration incomplète. Réessayez ou lancez xapp-signer setup-ios plus tard.
chinesesimplified.ToolsFailed=设置未完成。请重试或稍后运行 xapp-signer setup-ios。
japanese.ToolsFailed=設定が完了していません。再試行するか、後で xapp-signer setup-ios を実行してください。
italian.ExistingFile=File già presente. Scegli una cartella diversa.
english.ExistingFile=This file already exists. Choose a different folder.
spanish.ExistingFile=El archivo ya existe. Elige otra carpeta.
french.ExistingFile=Ce fichier existe déjà. Choisissez un autre dossier.
chinesesimplified.ExistingFile=文件已存在。请选择其他文件夹。
japanese.ExistingFile=ファイルがすでに存在します。別のフォルダーを選択してください。
italian.OldVersion=Disinstalla prima la versione precedente di XAppStudio.
english.OldVersion=Uninstall the previous version of XAppStudio first.
spanish.OldVersion=Desinstala primero la versión anterior de XAppStudio.
french.OldVersion=Désinstallez d’abord la version précédente de XAppStudio.
chinesesimplified.OldVersion=请先卸载旧版 XAppStudio。
japanese.OldVersion=先に以前のバージョンの XAppStudio をアンインストールしてください。
italian.ChangeDir=Disinstalla XAppStudio prima di cambiare cartella.
english.ChangeDir=Uninstall XAppStudio before changing folders.
spanish.ChangeDir=Desinstala XAppStudio antes de cambiar de carpeta.
french.ChangeDir=Désinstallez XAppStudio avant de changer de dossier.
chinesesimplified.ChangeDir=更改文件夹前请卸载 XAppStudio。
japanese.ChangeDir=フォルダーを変更する前に XAppStudio をアンインストールしてください。
italian.MoveLinks=Sposta prima i collegamenti esistenti di XAppStudio.
english.MoveLinks=Move the existing XAppStudio shortcuts first.
spanish.MoveLinks=Mueve primero los accesos directos existentes de XAppStudio.
french.MoveLinks=Déplacez d’abord les raccourcis existants de XAppStudio.
chinesesimplified.MoveLinks=请先移动现有的 XAppStudio 快捷方式。
japanese.MoveLinks=先に既存の XAppStudio のショートカットを移動してください。
italian.RetryRemoval=Chiudi XAppStudio, verifica i file e i rinnovi USB e riprova.
english.RetryRemoval=Close XAppStudio, check the files and USB renewals, then try again.
spanish.RetryRemoval=Cierra XAppStudio, revisa los archivos y las renovaciones por USB y vuelve a intentarlo.
french.RetryRemoval=Fermez XAppStudio, vérifiez les fichiers et les renouvellements USB, puis réessayez.
chinesesimplified.RetryRemoval=请关闭 XAppStudio，检查文件和 USB 续期任务，然后重试。
japanese.RetryRemoval=XAppStudio を閉じ、ファイルと USB 更新タスクを確認してから再試行してください。

[Tasks]
Name: "iostools"; Description: "{cm:IosTools}"; Check: not WizardSilent

[Files]
Source: "{#Stage}\payload\*"; DestDir: "{app}"; Flags: recursesubdirs ignoreversion
; Initialize the shared preference without replacing a user's selection.
Source: "{#Stage}\it.txt"; DestDir: "{localappdata}\XAppSigner"; DestName: "language.txt"; Languages: italian; Flags: onlyifdoesntexist uninsneveruninstall
Source: "{#Stage}\en.txt"; DestDir: "{localappdata}\XAppSigner"; DestName: "language.txt"; Languages: english; Flags: onlyifdoesntexist uninsneveruninstall
Source: "{#Stage}\es.txt"; DestDir: "{localappdata}\XAppSigner"; DestName: "language.txt"; Languages: spanish; Flags: onlyifdoesntexist uninsneveruninstall
Source: "{#Stage}\fr.txt"; DestDir: "{localappdata}\XAppSigner"; DestName: "language.txt"; Languages: french; Flags: onlyifdoesntexist uninsneveruninstall
Source: "{#Stage}\zh.txt"; DestDir: "{localappdata}\XAppSigner"; DestName: "language.txt"; Languages: chinesesimplified; Flags: onlyifdoesntexist uninsneveruninstall
Source: "{#Stage}\ja.txt"; DestDir: "{localappdata}\XAppSigner"; DestName: "language.txt"; Languages: japanese; Flags: onlyifdoesntexist uninsneveruninstall

[Icons]
Name: "{userprograms}\XAppStudio"; Filename: "{app}\dist\xapp-gui.exe"; WorkingDir: "{app}"
Name: "{userdesktop}\XAppStudio"; Filename: "{app}\dist\xapp-gui.exe"; WorkingDir: "{app}"

[Run]
Filename: "{app}\dist\xapp-gui.exe"; WorkingDir: "{app}"; Flags: nowait skipifsilent; Check: RestartAfterUpdate

[Code]
function RestartAfterUpdate: Boolean;
begin
  Result := ExpandConstant('{param:XAPPUPDATE|0}') = '1';
end;

const
  UninstallKey = 'Software\Microsoft\Windows\CurrentVersion\Uninstall\XAppSigner';

procedure CheckFile(const RelativePath: String; FreshInstall: Boolean);
var
  Path: String;
  Stream: TFileStream;
begin
  Path := ExpandConstant('{app}\') + RelativePath;
  if not FileExists(Path) then exit;
  if FreshInstall then
    RaiseException(CustomMessage('ExistingFile') + ' ' + Path);
  Stream := TFileStream.Create(Path, fmOpenReadWrite or fmShareExclusive);
  Stream.Free;
end;

procedure CheckFiles(FreshInstall: Boolean);
begin
  #include Stage + "\files.iss"
end;

procedure CurStepChanged(CurStep: TSetupStep);
var
  ResultCode: Integer;
begin
  if (CurStep <> ssPostInstall) or WizardSilent then exit;
  if not WizardIsTaskSelected('iostools') then exit;
  WizardForm.StatusLabel.Caption := CustomMessage('IosTools');
  repeat
    if Exec(ExpandConstant('{app}\dist\xapp-signer.exe'), 'setup-ios',
        ExpandConstant('{app}'), SW_SHOWNORMAL, ewWaitUntilTerminated, ResultCode) then
      if ResultCode = 0 then exit;
    Log(Format('setup-ios failed (%d)', [ResultCode]));
  until MsgBox(CustomMessage('ToolsFailed'), mbError, MB_RETRYCANCEL) <> IDRETRY;
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Previous: String;
  Upgrade: Boolean;
begin
  if RegKeyExists(HKCU, UninstallKey) then begin
    Result := CustomMessage('OldVersion');
    exit;
  end;
  Upgrade := RegQueryStringValue(HKCU, UninstallKey + '_is1', 'InstallLocation', Previous);
  if Upgrade and (CompareText(RemoveBackslashUnlessRoot(Previous), ExpandConstant('{app}')) <> 0) then
    Result := CustomMessage('ChangeDir')
  else if not Upgrade and (FileExists(ExpandConstant('{userdesktop}\XAppStudio.lnk')) or
      FileExists(ExpandConstant('{userprograms}\XAppStudio.lnk'))) then
    Result := CustomMessage('MoveLinks')
  else
    try
      CheckFiles(not Upgrade);
    except
      Result := GetExceptionMessage;
    end;
end;

function IsRenewal(const Name: String): Boolean;
var
  I: Integer;
begin
  Result := (Length(Name) = 26) and (Pos('XApp Signer - ', Name) = 1);
  if Result then
    for I := 15 to 26 do
      if Pos(Name[I], '0123456789ABCDEF') = 0 then Result := False;
end;

procedure RemoveRenewals;
var
  Scheduler, Root, Tasks, Task, Actions, Action: Variant;
  I: Integer;
  Prefix, BackgroundPrefix, Name: String;
begin
  Scheduler := CreateOleObject('Schedule.Service');
  Scheduler.Connect();
  Root := Scheduler.GetFolder('\');
  Tasks := Root.GetTasks(0);
  Prefix := ExpandConstant('-NoProfile -File "{app}\install.ps1" -Ipa "');
  BackgroundPrefix := ExpandConstant('-NoProfile -NonInteractive -WindowStyle Hidden -File "{app}\install.ps1" -Ipa "');
  for I := Tasks.Count downto 1 do begin
    Task := Tasks.Item(I);
    Name := Task.Name;
    if IsRenewal(Name) then begin
      Actions := Task.Definition.Actions;
      if Actions.Count = 1 then begin
        Action := Actions.Item(1);
        if ((CompareText(Action.Path, ExpandConstant('{app}\dist\xapp-signer.exe')) = 0)
          and (Pos('renewal run ', String(Action.Arguments)) = 1))
          or ((CompareText(Action.Path, ExpandConstant('{app}\dist\xapp-gui.exe')) = 0)
          and (Pos('--renew-usb ', String(Action.Arguments)) = 1))
          or ((CompareText(ExtractFileName(Action.Path), 'pwsh.exe') = 0)
          and ((CompareText(Copy(String(Action.Arguments), 1, Length(Prefix)), Prefix) = 0)
            or (CompareText(Copy(String(Action.Arguments), 1, Length(BackgroundPrefix)), BackgroundPrefix) = 0))) then
          Root.DeleteTask(Name, 0);
      end;
    end;
  end;
end;

procedure CurUninstallStepChanged(Step: TUninstallStep);
begin
  if Step = usUninstall then begin
    try
      CheckFiles(False);
      RemoveRenewals;
    except
      SuppressibleMsgBox(CustomMessage('RetryRemoval') + #13#10 + GetExceptionMessage, mbError, MB_OK, IDOK);
      Abort;
    end;
  end;
end;

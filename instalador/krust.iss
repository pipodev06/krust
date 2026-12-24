; Instalador de Krust para Windows (Inno Setup 6). Se genera con `python instalador/crear.py`,
; que pasa la versión y la ruta del ejecutable.

#ifndef Version
  #error Usa «python instalador/crear.py» para generar el instalador.
#endif

[Setup]
; No cambiar: identifica a Krust para actualizar y desinstalar.
AppId={{6B0E0B53-3C0B-4B0E-9C39-6B7D2C1F8A54}
AppName=Krust
AppVersion={#Version}
AppVerName=Krust {#Version}
VersionInfoVersion={#Version}
AppPublisher=pipodev06
; Solo para el usuario actual: no pide permisos de administrador.
PrivilegesRequired=lowest
; Krust se abre desde el instalador y heredaría esta protección: sus terminales no podrían usar
; enlaces simbólicos (cargo, pnpm). Sin permisos de administrador, aquí no protege de nada.
RedirectionGuard=no
DefaultDirName={localappdata}\Programs\Krust
DisableProgramGroupPage=yes
DisableDirPage=auto
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.17763
OutputDir=salida
OutputBaseFilename=krust-{#Version}-instalador
SetupIconFile=..\recursos\icono\krust.ico
UninstallDisplayIcon={app}\krust.exe
LicenseFile=..\LICENSE
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
ChangesEnvironment=yes
; Si Krust está abierto, pregunta antes de cerrarlo.
CloseApplications=yes
RestartApplications=no

[Languages]
Name: "es"; MessagesFile: "compiler:Languages\Spanish.isl"

[Tasks]
Name: "explorador"; Description: "Agregar «Abrir en Krust» al menú de las carpetas"
Name: "ruta"; Description: "Poder escribir «krust» en cualquier terminal (PATH)"
Name: "escritorio"; Description: "Crear un acceso directo en el escritorio"; Flags: unchecked

[Files]
Source: "{#Ejecutable}"; DestDir: "{app}"; DestName: "krust.exe"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"; Flags: ignoreversion
Source: "..\recursos\fuentes\OFL-JetBrainsMono.txt"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Krust"; Filename: "{app}\krust.exe"
Name: "{autodesktop}\Krust"; Filename: "{app}\krust.exe"; Tasks: escritorio

[Registry]
; Sobre una carpeta, en el fondo de una carpeta abierta y sobre una unidad.
#define Menu(str Clase) \
  "Root: HKCU; Subkey: ""Software\Classes\" + Clase + "\shell\Krust""; ValueType: string; ValueData: ""Abrir en Krust""; Flags: uninsdeletekey; Tasks: explorador" + NewLine + \
  "Root: HKCU; Subkey: ""Software\Classes\" + Clase + "\shell\Krust""; ValueType: string; ValueName: ""Icon""; ValueData: ""{app}\krust.exe""; Tasks: explorador" + NewLine + \
  "Root: HKCU; Subkey: ""Software\Classes\" + Clase + "\shell\Krust\command""; ValueType: string; ValueData: """"""{app}\krust.exe"""" """"%V""""""; Tasks: explorador"
#emit Menu("Directory")
#emit Menu("Directory\Background")
#emit Menu("Drive")

[Run]
Filename: "{app}\krust.exe"; Description: "Abrir Krust"; Flags: nowait postinstall skipifsilent
; Al actualizarse, Krust pide con /ABRIR=1 que se le vuelva a abrir.
Filename: "{app}\krust.exe"; Flags: nowait; Check: DebeAbrirse

[Code]
const
  ClaveEntorno = 'Environment';

function DebeAbrirse: Boolean;
begin
  Result := WizardSilent and (ExpandConstant('{param:ABRIR|0}') = '1');
end;

{ Devuelve la lista sin la carpeta indicada; el resto queda como estaba. }
function SinCarpeta(Lista, Carpeta: String): String;
var
  Parte: String;
  Corte: Integer;
begin
  Result := '';
  while Lista <> '' do
  begin
    Corte := Pos(';', Lista);
    if Corte = 0 then
      Corte := Length(Lista) + 1;
    Parte := Copy(Lista, 1, Corte - 1);
    Delete(Lista, 1, Corte);
    if (Parte <> '') and (CompareText(RemoveBackslash(Parte), Carpeta) <> 0) then
    begin
      if Result <> '' then
        Result := Result + ';';
      Result := Result + Parte;
    end;
  end;
end;

{ Agrega o quita Krust del PATH del usuario. Si no se puede leer, no se toca. }
procedure CambiarPath(Agregar: Boolean);
var
  Actual, Nueva, Carpeta: String;
begin
  Carpeta := ExpandConstant('{app}');
  if not RegQueryStringValue(HKCU, ClaveEntorno, 'Path', Actual) then
  begin
    if RegValueExists(HKCU, ClaveEntorno, 'Path') then
      Exit;
    Actual := '';
  end;
  if Agregar = (Pos(';' + Lowercase(Carpeta) + ';', ';' + Lowercase(Actual) + ';') > 0) then
    Exit;
  Nueva := SinCarpeta(Actual, Carpeta);
  if Agregar then
  begin
    if Nueva <> '' then
      Nueva := Nueva + ';';
    Nueva := Nueva + Carpeta;
  end;
  RegWriteExpandStringValue(HKCU, ClaveEntorno, 'Path', Nueva);
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep = ssPostInstall then
    CambiarPath(WizardIsTaskSelected('ruta'));
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usUninstall then
    CambiarPath(False);
end;

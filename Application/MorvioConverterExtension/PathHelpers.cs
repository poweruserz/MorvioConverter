// <copyright file="MorvioConverterExtension.cs" company="AAllard">License: http://www.gnu.org/licenses/gpl.html GPL version 3.</copyright>

namespace MorvioConverterExtension
{
    using System.IO;
    using System;
    using Microsoft.Win32;

    public static class PathHelpers
    {
        private static RegistryKey morvioConverterRegistryKey;
        private static string morvioConverterPath;

        public static string UserSettingsFilePath => Path.Combine(PathHelpers.GetUserDataFolderPath, "Settings.user.xml");

        public static string DefaultSettingsFilePath
        {
            get
            {
                string pathToMorvioConverterExecutable = PathHelpers.MorvioConverterPath;
                if (string.IsNullOrEmpty(pathToMorvioConverterExecutable))
                {
                    return null;
                }

                return Path.Combine(Path.GetDirectoryName(pathToMorvioConverterExecutable), "Settings.default.xml");
            }
        }

        public static RegistryKey MorvioConverterRegistryKey
        {
            get
            {
                if (PathHelpers.morvioConverterRegistryKey == null)
                {
                    PathHelpers.morvioConverterRegistryKey = Registry.CurrentUser.OpenSubKey(@"Software\MorvioConverter");
                    if (PathHelpers.morvioConverterRegistryKey == null)
                    {
                        throw new Exception("Can't retrieve Morvio Converter registry entry.");
                    }
                }

                return PathHelpers.morvioConverterRegistryKey;
            }
        }

        public static string MorvioConverterPath
        {
            get
            {
                if (string.IsNullOrEmpty(PathHelpers.morvioConverterPath))
                {
                    PathHelpers.morvioConverterPath = PathHelpers.MorvioConverterRegistryKey.GetValue("Path") as string;
                }

                return PathHelpers.morvioConverterPath;
            }
        }

        public static string GetUserDataFolderPath
        {
            get
            {
                string path = System.Environment.GetFolderPath(System.Environment.SpecialFolder.LocalApplicationData);
                path = Path.Combine(path, "MorvioConverter");

                if (!Directory.Exists(path))
                {
                    Directory.CreateDirectory(path);
                }

                return path;
            }
        }
    }
}

// <copyright file="CompappConverterExtension.cs" company="AAllard">License: http://www.gnu.org/licenses/gpl.html GPL version 3.</copyright>

namespace CompappConverterExtension
{
    using System.IO;
    using System;
    using Microsoft.Win32;

    public static class PathHelpers
    {
        private static RegistryKey compappConverterRegistryKey;
        private static string compappConverterPath;

        public static string UserSettingsFilePath => Path.Combine(PathHelpers.GetUserDataFolderPath, "Settings.user.xml");

        public static string DefaultSettingsFilePath
        {
            get
            {
                string pathToCompappConverterExecutable = PathHelpers.CompappConverterPath;
                if (string.IsNullOrEmpty(pathToCompappConverterExecutable))
                {
                    return null;
                }

                return Path.Combine(Path.GetDirectoryName(pathToCompappConverterExecutable), "Settings.default.xml");
            }
        }

        public static RegistryKey CompappConverterRegistryKey
        {
            get
            {
                if (PathHelpers.compappConverterRegistryKey == null)
                {
                    PathHelpers.compappConverterRegistryKey = Registry.CurrentUser.OpenSubKey(@"Software\CompappConverter");
                    if (PathHelpers.compappConverterRegistryKey == null)
                    {
                        throw new Exception("Can't retrieve Compapp Converter registry entry.");
                    }
                }

                return PathHelpers.compappConverterRegistryKey;
            }
        }

        public static string CompappConverterPath
        {
            get
            {
                if (string.IsNullOrEmpty(PathHelpers.compappConverterPath))
                {
                    PathHelpers.compappConverterPath = PathHelpers.CompappConverterRegistryKey.GetValue("Path") as string;
                }

                return PathHelpers.compappConverterPath;
            }
        }

        public static string GetUserDataFolderPath
        {
            get
            {
                string path = System.Environment.GetFolderPath(System.Environment.SpecialFolder.LocalApplicationData);
                path = Path.Combine(path, "CompappConverter");

                if (!Directory.Exists(path))
                {
                    Directory.CreateDirectory(path);
                }

                return path;
            }
        }
    }
}

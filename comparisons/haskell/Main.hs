{-# LANGUAGE ScopedTypeVariables #-}
module Main where

import Control.Exception
import Control.Monad (forM_)
import qualified Data.ByteString as B
import qualified Data.ByteString.Char8 as C
import Records
import Pipeline
import System.Environment (getArgs)
import System.Exit
import System.IO
import System.IO.Error (ioeGetErrorString)
import System.Posix.Signals (installHandler, sigPIPE, Handler(Ignore))

putView :: View -> IO ()
putView view = viewBytes view >>= B.hPut stdout . B.pack

printValue :: Index -> String -> IO Bool
printValue index key = do
  found <- findValue index key
  case found of
    Nothing -> pure False
    Just view -> putView view >> B.hPut stdout (C.pack "\n") >> pure True

recordsCommand :: String -> FilePath -> [String] -> IO Int
recordsCommand command path extra = do
  (bytes, size) <- readInput path
  index <- parse bytes size
  case command of
    "records" -> do
      putStrLn (show (length (entries index)))
      forM_ (entries index) $ \(key, _) -> putView key >> putStrLn ""
      pure 0
    "query" | [key] <- extra -> do
      found <- printValue index key
      pure (if found then 0 else 3)
    "recover" -> do
      found <- printValue index "a"
      if not found || size < 3 then ioError (userError "recover") else do
        let (owner, n) = recover index
        writeByte owner 2 110
        reparsed <- parse owner n
        _ <- printValue reparsed "a"
        pure 0
    _ -> ioError (userError "command")

run :: [String] -> IO Int
run ["pipeline", name] = do
  input <- B.getContents
  observation <- runPipeline name input
  putStrLn (render observation)
  pure 0
run ["query", path, key] = recordsCommand "query" path [key]
run [command, path] | command `elem` ["records", "recover"] = recordsCommand command path []
run _ = ioError (userError "usage")

main :: IO ()
main = do
  _ <- installHandler sigPIPE Ignore Nothing
  hSetBinaryMode stdin True
  hSetBinaryMode stdout True
  result <- try (getArgs >>= run >>= \status -> hFlush stdout >> pure status)
  status <- case result of
    Right code -> pure code
    Left e | Just (ParseError reason offset) <- fromException e ->
      hPutStrLn stderr (reason ++ " at " ++ show offset) >> pure 2
    Left e | Just io <- fromException e, ioeGetErrorString io == "too large" ->
      hPutStrLn stderr "too large" >> pure 1
    Left (_ :: SomeException) -> hPutStrLn stderr "io error" >> pure 1
  if status == 0 then exitSuccess else exitWith (ExitFailure status)
